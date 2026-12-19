// SPDX-License-Identifier: MIT
//! M11 inspections. The caller owns a read snapshot and must retain the exact
//! authority/publication admission through its final authority recheck. This
//! module never installs a SQLite hook (the Worker owns its instruction budget).
use super::{Backend, Context, input, invalid, sql_error, too_large, unsupported,
    MAX_CANDIDATES, MAX_FIELDS, MAX_TEMPLATES, MAX_OBJECT_BYTES,
    MAX_RECORD_BYTES, MAX_RESULT_BYTES, TOKEN_RESERVE};
#[cfg(not(meguri_native_server))]
use super::MAX_PAGE_WORK_BYTES;
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use meguri_model::proto::{BlobMessage, notetype::{NotetypeConfig, FieldConfig, TemplateConfig}};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;
use unicase::UniCase;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

const CHECK_SCOPE: &str = "stored_references_and_layouts_v1";
const MAX_NAME: usize = 1024;
#[cfg(meguri_native_server)]
pub(super) const CHECK_CANDIDATES: usize = 20_000;
#[cfg(not(meguri_native_server))]
pub(super) const CHECK_CANDIDATES: usize = MAX_CANDIDATES;
#[cfg(meguri_native_server)]
pub(super) const CHECK_WORK_BYTES: usize = 32 * 1024 * 1024;
#[cfg(not(meguri_native_server))]
pub(super) const CHECK_WORK_BYTES: usize = MAX_PAGE_WORK_BYTES;
#[cfg(meguri_native_server)]
const KEY_BATCH: usize = 256;
#[cfg(not(meguri_native_server))]
const KEY_BATCH: usize = 1;
const CACHE_ENTRIES: usize = 4096;

pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let name = json!({"type":"string","maxLength":1024});
    vec![
        ("check_collection", "Read-only stored-reference and layout inspection, ordered by notes, cards, fields, templates, note types, then decks and by stored key. Returns findings (object, stored_key decimal strings, issue codes), examined_rows, scope and next_cursor; scan_incomplete appears only on a work-limited page. limit defaults to 20, maximum 50 finding records; native examines at most 20,000 candidates and 32 MiB decoded work per page, reusing bounded layout/reference caches; Worker retains 200 candidates, 2 MiB and its host instruction ceiling. At most 256 fields and 500 templates per layout. Native returns a resumable page after 500 ms between bounded operations, with an outer 300-million SQLite instruction / 12-second ceiling. Note fields plus tags above 128 KiB or raw notes above 512 KiB fail result_too_large; other single objects are capped at 128 KiB and aggregate note types at 512 KiB. Checks note field counts, missing note types/notes/current and home decks/templates/presets, orphan layout children and invalid layout/configuration. No repair, whole-file SQLite integrity scan, scheduling audit, media check, card generation or exact totals. Findings describe committed server data, not unsent device edits.",
            json!({"type":"object","additionalProperties":false,"properties":{
                "limit":{"type":"integer","minimum":1,"maximum":50,"default":20},
                "cursor":{"type":"string","minLength":1,"maxLength":2048}}})),
        ("validate_note_type", "Read-only validation of a complete normal or cloze draft: name, ordered field names, zero-based sort_field, ordered templates (name/front/back), optional css. Optional note_type_id identifies the live type being edited and must exist; omission validates a new type without allocating an ID. Applies save name normalization and live name uniqueness, then returns normalized draft, valid and issues in notetypes/validation V4 order. Issues contain fixed codes, zero-based template/earlier_template positions, side and offending field where applicable. At most 256 fields, 500 templates, 1024 bytes per name, 256 KiB request and 128 KiB normalized draft; bounded live-name collision checks. Does not render or execute content, validate browser formats/options, plan structural changes or save anything.",
            json!({"type":"object","additionalProperties":false,"required":["draft"],"properties":{
                "note_type_id":{"type":"string","pattern":"^[0-9]{1,19}$","description":"Positive decimal ID in signed 64-bit range."},
                "draft":{"type":"object","additionalProperties":false,
                    "required":["name","kind","fields","sort_field","templates"],"properties":{
                        "name":name,"kind":{"type":"string","enum":["normal","cloze"]},
                        "fields":{"type":"array","maxItems":256,"items":name},
                        "sort_field":{"type":"integer","minimum":0,"maximum":255},
                        "css":{"type":"string"},
                        "templates":{"type":"array","maxItems":500,"items":{
                            "type":"object","additionalProperties":false,"required":["name","front","back"],
                            "properties":{"name":name,"front":{"type":"string"},"back":{"type":"string"}}}}}}}}))]
}

// Duplicate object members must be refused in the raw adapter before Value is
// constructed. Derived structs also refuse duplicates when parsed via Backend::parse.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckInput {
    #[serde(default, deserialize_with = "non_null")] limit: Option<usize>,
    #[serde(default, deserialize_with = "non_null")] cursor: Option<String>,
}
fn non_null<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidateInput {
    draft: Draft,
    #[serde(default, deserialize_with = "non_null")] note_type_id: Option<String>,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind { Normal, Cloze }
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Draft { name: String, kind: Kind, fields: Vec<String>, sort_field: usize,
    templates: Vec<Template>, #[serde(default, deserialize_with = "non_null", skip_serializing_if = "Option::is_none")] css: Option<String> }
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Template { name: String, front: String, back: String }

pub(super) fn query(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value) -> Result<Value> {
    if ctx.account.len() > 256 || ctx.publication.len() > 256 { return Err(unsupported()); }
    // Serde structs also accept positional arrays. Enforce the published
    // object shapes, including nested drafts/templates, before typed decoding.
    Backend::validate_read(name, args)?;
    let result = match name {
        "check_collection" => check(backend, c, ctx, serde_json::from_value(args.clone()).map_err(|_| invalid())?)?,
        "validate_note_type" => validate(c, serde_json::from_value(args.clone()).map_err(|_| invalid())?)?,
        _ => return Err(invalid()),
    };
    if super::size(&result)? > MAX_RESULT_BYTES { return Err(too_large()); }
    Ok(result)
}

fn unique_names(names: impl Iterator<Item = String>) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for mut name in names {
        while seen.contains(&UniCase::new(name.clone())) { name.push('+'); }
        if name.len() > MAX_NAME { return Err(too_large()); }
        seen.insert(UniCase::new(name.clone())); out.push(name);
    }
    Ok(out)
}
fn issue(code: &'static str, template: usize, side: Option<&'static str>) -> Value {
    let mut result = json!({"code":code,"template":template});
    if let Some(side) = side { result["side"] = json!(side); }
    result
}
fn validate(c: &Connection, input: ValidateInput) -> Result<Value> {
    let mut draft = input.draft;
    if draft.fields.len() > MAX_FIELDS || draft.templates.len() > MAX_TEMPLATES || draft.sort_field >= MAX_FIELDS
        || std::iter::once(&draft.name).chain(draft.fields.iter()).chain(draft.templates.iter().map(|t| &t.name)).any(|n| n.len() > MAX_NAME) {
        return Err(invalid());
    }
    let id = input.note_type_id.as_deref().map(input::id).transpose()?;
    table_keys(c, "notetypes", false)?;
    name_index(c)?;
    if let Some(id) = id {
        if !exists(c, "notetypes", id)? { return Err(Error::new("not_found")); }
    }
    // N4. No field/template reference rewrites: this is a complete proposed
    // draft, not a rename action, and normalization alone never rewrites text.
    draft.name = draft.name.replace('"', "").nfc().collect();
    draft.fields = draft.fields.into_iter().map(|name| {
        let name: String = name.nfc().filter(|ch| !matches!(ch, ':' | '{' | '}' | '"')).collect();
        name.trim().trim_start_matches(|ch: char| matches!(ch, '#' | '/' | '^') || ch.is_whitespace()).to_owned()
    }).collect();
    for t in &mut draft.templates { t.name = t.name.nfc().filter(|ch| *ch != '"').collect(); }
    if super::size(&draft)? > MAX_RECORD_BYTES { return Err(too_large()); }
    if draft.name.is_empty() || draft.fields.is_empty() || draft.templates.is_empty()
        || draft.fields.iter().any(String::is_empty) || draft.templates.iter().any(|t| t.name.is_empty()) {
        return Ok(json!({"valid":false,"issues":[{"code":"invalid_notetype"}],"draft":draft}));
    }
    let normalized = unique_names(draft.templates.iter().map(|t| t.name.clone()))?;
    for (t, name) in draft.templates.iter_mut().zip(normalized) { t.name = name; }
    draft.fields = unique_names(draft.fields.into_iter())?;
    draft.sort_field = draft.sort_field.min(draft.fields.len() - 1);
    // The verified name index gives bounded point lookups. Refuse rather than
    // loop through an arbitrarily large live collision chain.
    let mut available = false;
    for _ in 0..MAX_CANDIDATES {
        let other: Option<i64> = c.query_row(
            "SELECT id FROM notetypes INDEXED BY idx_notetypes_name WHERE name=?1 COLLATE unicase AND (?2 IS NULL OR id!=?2) LIMIT 1",
            params![draft.name, id], |r| r.get(0))
            .optional().map_err(sql_error)?;
        if other.is_none() { available = true; break; }
        draft.name.push('+');
        if draft.name.len() > MAX_NAME { return Err(too_large()); }
    }
    if !available || draft.name.len() > MAX_NAME || super::size(&draft)? > MAX_RECORD_BYTES { return Err(too_large()); }
    let issues = template_issues(&draft);
    Ok(json!({"valid":issues.is_empty(),"issues":issues,"draft":draft}))
}

#[derive(Default)]
struct Analysis<'a> { references: Vec<&'a str>, cloze: bool, error: bool }
// T2–T6/T11. Iterative and linear in input bytes, including malformed text.
// Cache token starts: an unterminated comment/tag must not cause repeated scans
// of the remaining text when the other token kind keeps advancing.
fn analyze(mut text: &str) -> Analysis<'_> {
    const DIRECTIVE: &str = "{{=<% %>=}}";
    let trimmed = text.trim_start();
    let (open, close) = if trimmed.starts_with(DIRECTIVE) {
        text = trimmed;
        while let Some(rest) = text.strip_prefix(DIRECTIVE) { text = rest; }
        ("<%", "%>")
    } else { ("{{", "}}") };
    // Cache each next opener, including an exhausted search. Only the winning
    // opener searches for a closer; a losing opener never scans a suffix again.
    fn opener(text: &str, from: usize, needle: &str, cached: &mut Option<Option<usize>>) -> Option<usize> {
        if let Some(found) = *cached {
            if found.is_none_or(|at| at >= from) { return found; }
        }
        let found = text[from..].find(needle).map(|at| from + at);
        *cached = Some(found);
        found
    }
    let last_tag = text.rfind(close);
    let last_comment = text.rfind("-->");
    let mut tag = None;
    let mut comment = None;
    let mut at = 0;
    let mut stack = Vec::new();
    let mut result = Analysis::default();
    while at < text.len() {
        let tag_start = opener(text, at, open, &mut tag)
            .filter(|start| last_tag.is_some_and(|end| end >= start + open.len()));
        let comment_start = opener(text, at, "<!--", &mut comment)
            .filter(|start| last_comment.is_some_and(|end| end >= start + 4));
        let (start, is_comment) = match (tag_start, comment_start) {
            (Some(t), Some(c)) if c < t => (c, true),
            (Some(t), _) => (t, false),
            (None, Some(c)) => (c, true),
            (None, None) => break,
        };
        let (opening, closing) = if is_comment { ("<!--", "-->") } else { (open, close) };
        let inner = start + opening.len();
        // rfind above proves that this closer exists after the opener.
        let end = inner + text[inner..].find(closing).unwrap() + closing.len();
        if !is_comment {
            let content = text[start + open.len()..end - close.len()].trim_start_matches('{').trim();
            let marker = content.as_bytes().first().copied();
            if content.len() >= 2 && matches!(marker, Some(b'#' | b'^' | b'/')) {
                let key = content[1..].trim_start();
                if marker == Some(b'/') {
                    if stack.pop() != Some(key) { result.error = true; }
                } else {
                    stack.push(key);
                    if !cloze_section(key) { result.references.push(key); }
                }
            } else {
                let mut pieces = content.rsplit(':');
                result.references.push(pieces.next().unwrap_or(""));
                result.cloze |= pieces.any(|p| p == "cloze");
            }
        }
        at = end;
    }
    result.error |= !stack.is_empty();
    result
}
fn cloze_section(key: &str) -> bool {
    let Some(number) = key.strip_prefix('c') else { return false; };
    let digits = number.strip_prefix('+').unwrap_or(number);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u32>().is_ok()
}
fn card_special(front: &str) -> bool {
    // V3's duplicate-front exception examines the literal normal-delimiter
    // form even inside comments or alternate-delimiter text.
    front.as_bytes().windows(2).enumerate().filter(|(_, bytes)| *bytes == b"{{").any(|(at, _)| {
        let rest = front[at + 2..].trim_start();
        rest.strip_prefix("Card").is_some_and(|s| s.trim_start().starts_with("}}"))
    })
}
fn template_issues(draft: &Draft) -> Vec<Value> {
    let mut issues = Vec::new();
    let mut fronts = std::collections::BTreeMap::new();
    for (position, t) in draft.templates.iter().enumerate() {
        if card_special(&t.front) { continue; }
        if let Some(&earlier) = fronts.get(t.front.as_str()) {
            let mut found = issue("duplicate_front", position, Some("front")); found["earlier_template"] = json!(earlier); issues.push(found);
        } else { fronts.insert(t.front.as_str(), position); }
    }
    let mut first_cloze = (false, false);
    for (position, t) in draft.templates.iter().enumerate() {
        let front = analyze(&t.front); let back = analyze(&t.back);
        if position == 0 { first_cloze = (front.cloze, back.cloze); }
        if front.error || back.error {
            issues.push(issue("template_parse_error", position, Some(if front.error { "front" } else { "back" })));
        } else if front.references.is_empty() {
            issues.push(issue("no_front_field", position, Some("front")));
        } else {
            let unknown = [(&front, "front"), (&back, "back")].into_iter().find_map(|(analysis, side)| {
                analysis.references.iter().find(|key| !key.is_empty() && !matches!(**key,
                    "FrontSide" | "Card" | "CardFlag" | "Deck" | "Subdeck" | "Tags" | "Type" | "CardID")
                    && !draft.fields.iter().any(|f| f.as_str() == **key)).map(|key| (*key, side))
            });
            if let Some((key, side)) = unknown {
                let mut found = issue("unknown_field", position, Some(side)); found["field"] = json!(key); issues.push(found);
            }
        }
    }
    if draft.kind == Kind::Cloze && (!first_cloze.0 || !first_cloze.1) {
        issues.push(issue("missing_cloze", 0, Some(if !first_cloze.0 { "front" } else { "back" })));
    }
    issues
}

// Separate cursor domain, because stored damaged keys can be zero/negative and
// fields/templates have compound keys. Never use OFFSET on a sparse scan.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor { context: Context, scope: String, limit: usize, phase: u8, after: Option<(i64, i64)> }
fn cursor_signature(backend: &Backend, ctx: &Context, body: &[u8]) -> Result<String> {
    // Reuse the backend's keyed primitive, with a separate digest domain for
    // this payload. The context in the signed body is checked after the MAC.
    let mut domain = b"mcp-integrity-page-v1\0".to_vec();
    domain.extend_from_slice(body);
    backend.revision(ctx, &super::crypto::digest(&domain))
}
fn decode(backend: &Backend, ctx: &Context, limit: usize, token: Option<&str>) -> Result<Cursor> {
    let Some(token) = token else { return Ok(Cursor { context: ctx.clone(), scope: CHECK_SCOPE.into(), limit, phase: 0, after: None }); };
    if token.is_empty() || token.len() > TOKEN_RESERVE { return Err(invalid()); }
    let (body, signature) = token.split_once('.').ok_or_else(invalid)?;
    let body = URL_SAFE_NO_PAD.decode(body).map_err(|_| invalid())?;
    let cursor: Cursor = Backend::parse(&body)?;
    let expected = cursor_signature(backend, &cursor.context, &body)?;
    if !super::crypto::same_digest(expected.as_bytes(), signature.as_bytes()) { return Err(invalid()); }
    if cursor.context != *ctx { return Err(super::conflict()); }
    if cursor.scope != CHECK_SCOPE || cursor.limit != limit || cursor.phase >= 6 { return Err(invalid()); }
    Ok(cursor)
}
fn encode(backend: &Backend, cursor: &Cursor) -> Result<String> {
    let body = serde_json::to_vec(cursor).map_err(|_| unsupported())?;
    let token = format!("{}.{}", URL_SAFE_NO_PAD.encode(&body), cursor_signature(backend, &cursor.context, &body)?);
    if token.len() > TOKEN_RESERVE { return Err(too_large()); }
    Ok(token)
}
const TABLES: [&str; 6] = ["notes", "cards", "fields", "templates", "notetypes", "decks"];

// Every point lookup and keyset step below depends on these parsed key shapes.
// Bound metadata reads as well: uploaded DDL must never introduce a view,
// generated key, sort or duplicate-key join into a candidate operation.
pub(super) fn table_keys(c: &Connection, table: &str, compound: bool) -> Result<()> {
    let shape: Option<(String, i64)> = c.query_row(
        "SELECT type,wr FROM pragma_table_list(?1) WHERE schema='main' LIMIT 1", [table],
        |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql_error)?;
    if shape != Some(("table".into(), i64::from(compound))) { return Err(unsupported()); }
    let mut q = c.prepare("SELECT name,type,pk,hidden FROM pragma_table_xinfo(?1,'main') LIMIT 65").map_err(sql_error)?;
    let mut rows = q.query([table]).map_err(sql_error)?;
    let mut count = 0;
    let mut keys = 0;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 || r.get::<_, i64>(3).map_err(sql_error)? != 0 { return Err(unsupported()); }
        let pk: i64 = r.get(2).map_err(sql_error)?;
        if pk == 0 { continue; }
        let name: String = r.get(0).map_err(sql_error)?;
        let ty: String = r.get(1).map_err(sql_error)?;
        let expected = match (compound, pk) {
            (false, 1) => "id", (true, 1) => "ntid", (true, 2) => "ord",
            _ => return Err(unsupported()),
        };
        if !name.eq_ignore_ascii_case(expected) || !ty.eq_ignore_ascii_case("INTEGER") { return Err(unsupported()); }
        keys += 1;
    }
    if keys != (if compound { 2 } else { 1 }) { return Err(unsupported()); }
    let mut q = c.prepare("SELECT name,origin FROM pragma_index_list(?1,'main') LIMIT 65").map_err(sql_error)?;
    let mut rows = q.query([table]).map_err(sql_error)?;
    let mut count = 0;
    let mut primary = None;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 { return Err(unsupported()); }
        if r.get::<_, String>(1).map_err(sql_error)? == "pk" {
            if !compound || primary.is_some() { return Err(unsupported()); }
            primary = Some(r.get::<_, String>(0).map_err(sql_error)?);
        }
    }
    // A rowid alias has no separate PK index (in particular, no PK DESC).
    if compound { index_keys(c, primary.as_deref().ok_or_else(unsupported)?, &["ntid", "ord"], "BINARY")?; }
    Ok(())
}
fn index_keys(c: &Connection, index: &str, expected: &[&str], collation: &str) -> Result<()> {
    let mut q = c.prepare("SELECT name,coll,[desc],key FROM pragma_index_xinfo(?1,'main') LIMIT 65").map_err(sql_error)?;
    let mut rows = q.query([index]).map_err(sql_error)?;
    let mut count = 0;
    let mut keys = 0;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 { return Err(unsupported()); }
        if !r.get::<_, bool>(3).map_err(sql_error)? { continue; }
        let name: Option<String> = r.get(0).map_err(sql_error)?;
        let coll: Option<String> = r.get(1).map_err(sql_error)?;
        if expected.get(keys).is_none_or(|e| name.as_deref().is_none_or(|n| !n.eq_ignore_ascii_case(e)))
            || coll.as_deref().is_none_or(|s| !s.eq_ignore_ascii_case(collation))
            || r.get::<_, bool>(2).map_err(sql_error)? { return Err(unsupported()); }
        keys += 1;
    }
    if keys != expected.len() { return Err(unsupported()); }
    Ok(())
}
pub(super) fn note_scope_index(c: &Connection) -> Result<()> {
    let partial: Option<bool> = c.query_row("SELECT partial FROM pragma_index_list('notes','main') WHERE name='idx_notes_mid' LIMIT 1", [], |r| r.get(0)).optional().map_err(sql_error)?;
    if partial != Some(false) { return Err(unsupported()); }
    index_keys(c, "idx_notes_mid", &["mid"], "BINARY")
}

fn name_index(c: &Connection) -> Result<()> {
    let mut q = c.prepare("SELECT name,partial FROM pragma_index_list('notetypes','main') LIMIT 65").map_err(sql_error)?;
    let mut rows = q.query([]).map_err(sql_error)?;
    let mut count = 0;
    let mut found = false;
    while let Some(r) = rows.next().map_err(sql_error)? {
        count += 1;
        if count > 64 { return Err(unsupported()); }
        if r.get::<_, String>(0).map_err(sql_error)? == "idx_notetypes_name" {
            if r.get::<_, bool>(1).map_err(sql_error)? { return Err(unsupported()); }
            found = true;
        }
    }
    if !found { return Err(unsupported()); }
    // Nonunique is sufficient: excluding the one edited row visits at most
    // two entries. This also detects a second live colliding name in damaged data.
    index_keys(c, "idx_notetypes_name", &["name"], "unicase")
}
fn next_keys(c: &Connection, cursor: &Cursor) -> Result<Vec<rusqlite::Result<(i64, i64)>>> {
    let table = TABLES[cursor.phase as usize];
    let compound = matches!(cursor.phase, 2 | 3);
    let columns = if compound { "ntid,ord" } else { "id,0" };
    let order = if compound { "ntid,ord" } else { "id" };
    let predicate = if compound { "(ntid,ord)>(?1,?2)" } else { "id>?1" };
    let sql = format!("SELECT {columns} FROM {table} {} ORDER BY {order} LIMIT {KEY_BATCH}", if cursor.after.is_some() { format!("WHERE {predicate}") } else { String::new() });
    let mut q = c.prepare(&sql).map_err(sql_error)?;
    let mut rows = match cursor.after {
        None => q.query([]),
        Some((id, ord)) if compound => q.query(params![id, ord]),
        Some((id, _)) => q.query([id]),
    }.map_err(sql_error)?;
    let mut keys = Vec::new();
    while let Some(r) = rows.next().map_err(sql_error)? {
        keys.push(r.get(0).and_then(|id| r.get(1).map(|ord| (id, ord))));
    }
    Ok(keys)
}
fn exists(c: &Connection, table: &str, id: i64) -> Result<bool> {
    // All callers supply compile-time table names, never request/collection text.
    c.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?1)"), [id], |r| r.get(0)).map_err(sql_error)
}
fn bounded_len(c: &Connection, table: &str, columns: &str, id: i64, cap: usize) -> Result<usize> {
    let expression = columns.split(',').map(|col| format!("coalesce(octet_length({col}),0)")).collect::<Vec<_>>().join("+");
    let bytes: i64 = c.query_row(&format!("SELECT {expression} FROM {table} WHERE id=?1"), [id], |r| r.get(0)).map_err(sql_error)?;
    let bytes = usize::try_from(bytes).map_err(|_| too_large())?;
    if bytes > cap { return Err(too_large()); } Ok(bytes)
}
fn blob<M: BlobMessage>(bytes: &[u8]) -> Option<meguri_model::proto::ProtoBlob<M>> {
    super::super::model_adapter::blob(bytes).ok()
}
#[derive(Default)]
struct Work {
    bytes: usize,
    references: BTreeMap<(&'static str, i64), bool>,
    layouts: BTreeMap<(&'static str, i64), (usize, bool, usize)>,
    kinds: BTreeMap<i64, Option<i32>>,
}
impl Work {
    fn exists(&mut self, c: &Connection, table: &'static str, id: i64) -> Result<bool> {
        if let Some(found) = self.references.get(&(table, id)) { return Ok(*found); }
        let found = exists(c, table, id)?;
        if self.references.len() == CACHE_ENTRIES { self.references.clear(); }
        self.references.insert((table, id), found);
        Ok(found)
    }
    fn kind(&mut self, c: &Connection, id: i64) -> Result<Option<i32>> {
        if let Some(kind) = self.kinds.get(&id) { return Ok(*kind); }
        self.charge(bounded_len(c, "notetypes", "config", id, MAX_RECORD_BYTES)?)?;
        let config: Option<Vec<u8>> = c.query_row("SELECT CASE WHEN typeof(config)='blob' THEN config END FROM notetypes WHERE id=?1", [id], |r| r.get(0)).map_err(sql_error)?;
        let kind = config.as_deref().and_then(blob::<NotetypeConfig>).map(|config| config.kind);
        if self.kinds.len() == CACHE_ENTRIES { self.kinds.clear(); }
        self.kinds.insert(id, kind);
        Ok(kind)
    }

    fn charge(&mut self, n: usize) -> Result<()> {
        self.bytes = self.bytes.checked_add(n).ok_or_else(too_large)?;
        if n > MAX_OBJECT_BYTES { return Err(too_large()); } Ok(())
    }
}
fn children(c: &Connection, table: &'static str, id: i64, cap: usize, work: &mut Work) -> Result<(usize, bool, usize)> {
    if let Some(layout) = work.layouts.get(&(table, id)) { return Ok(*layout); }
    let mut q = c.prepare(&format!("SELECT CASE WHEN typeof(ord)='integer' THEN ord END,coalesce(octet_length(name),0)+coalesce(octet_length(config),0) FROM {table} WHERE ntid=?1 ORDER BY ord LIMIT ?2")).map_err(sql_error)?;
    let mut rows = q.query(params![id, (cap + 1) as i64]).map_err(sql_error)?;
    let mut count = 0; let mut valid = true; let mut bytes = 0usize;
    while let Some(r) = rows.next().map_err(sql_error)? {
        if count == cap { return Err(too_large()); }
        let n = usize::try_from(r.get::<_, i64>(1).map_err(sql_error)?).map_err(|_| too_large())?;
        bytes = bytes.checked_add(n).ok_or_else(too_large)?;
        if bytes > MAX_OBJECT_BYTES { return Err(too_large()); }
        valid &= r.get::<_, Option<i64>>(0).map_err(sql_error)? == Some(count as i64);
        count += 1;
    }
    work.charge(bytes)?;
    let layout = (count, count > 0 && valid, bytes);
    if work.layouts.len() == CACHE_ENTRIES { work.layouts.clear(); }
    work.layouts.insert((table, id), layout);
    Ok(layout)
}
fn inspect(c: &Connection, phase: u8, key: (i64, i64), work: &mut Work) -> Result<Vec<&'static str>> {
    let (id, ord) = key; let mut issues = Vec::new();
    if id <= 0 { issues.push("invalid_identity"); }
    match phase {
        0 => {
            work.charge(bounded_len(c, "notes", "guid,tags,flds,sfld,data", id, MAX_OBJECT_BYTES)?)?;
            bounded_len(c, "notes", "flds,tags", id, MAX_RECORD_BYTES)?;
            let (mid, fields): (Option<i64>, Option<Vec<u8>>) = c.query_row(
                "SELECT CASE WHEN typeof(mid)='integer' THEN mid END,
                 CASE WHEN typeof(flds)='text' THEN CAST(flds AS BLOB) END FROM notes WHERE id=?1", [id],
                |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if mid.is_none_or(|mid| mid <= 0) { issues.push("invalid_note_type_reference"); }
            if let Some(mid) = mid {
                if !work.exists(c, "notetypes", mid)? { issues.push("missing_note_type"); }
                else {
                    let (ords, _, _) = children(c, "fields", mid, MAX_FIELDS, work)?;
                    if fields.as_ref().is_some_and(|f| f.iter().filter(|b| **b == 0x1f).count() + 1 != ords) {
                        issues.push("field_count_mismatch");
                    }
                }
            }
            if fields.as_deref().is_none_or(|f| std::str::from_utf8(f).is_err()) { issues.push("invalid_field_utf8"); }
        }
        1 => {
            let (nid, did, odid, ordinal): (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = c.query_row(
                "SELECT CASE WHEN typeof(nid)='integer' THEN nid END, CASE WHEN typeof(did)='integer' THEN did END,
                 CASE WHEN typeof(odid)='integer' THEN odid END, CASE WHEN typeof(ord)='integer' THEN ord END
                 FROM cards WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql_error)?;
            if nid.is_none_or(|v| v <= 0) || did.is_none_or(|v| v <= 0) || odid.is_none_or(|v| v < 0) { issues.push("invalid_card_reference"); }
            if let Some(nid) = nid {
                if !work.exists(c, "notes", nid)? { issues.push("missing_note"); }
                else {
                    let mid: Option<i64> = c.query_row("SELECT CASE WHEN typeof(mid)='integer' THEN mid END FROM notes WHERE id=?1", [nid], |r| r.get(0)).map_err(sql_error)?;
                    if let Some(mid) = mid {
                        if work.exists(c, "notetypes", mid)? {
                            if work.kind(c, mid)? == Some(0) {
                                let (templates, _, _) = children(c, "templates", mid, MAX_TEMPLATES, work)?;
                                if ordinal.is_some_and(|v| v < 0 || v as u64 >= templates as u64) { issues.push("missing_template"); }
                            }
                        }
                    }
                }
            }
            if let Some(did) = did {
                if !work.exists(c, "decks", did)? { issues.push("missing_current_deck"); }
            }
            if let Some(odid) = odid {
                if odid != 0 && !work.exists(c, "decks", odid)? { issues.push("missing_home_deck"); }
            }
            if ordinal.is_none_or(|v| !(0..=30000).contains(&v)) { issues.push("invalid_template_ordinal"); }
        }
        2 | 3 => {
            if !(0..=u32::MAX as i64).contains(&ord) { issues.push("invalid_layout_ordinal"); }
            if !work.exists(c, "notetypes", id)? { issues.push("orphan_layout_child"); }
            let table = TABLES[phase as usize];
            let n: i64 = c.query_row(&format!("SELECT coalesce(octet_length(name),0)+coalesce(octet_length(config),0) FROM {table} WHERE ntid=?1 AND ord=?2"), params![id, ord], |r| r.get(0)).map_err(sql_error)?;
            let n = usize::try_from(n).map_err(|_| too_large())?;
            if n > MAX_RECORD_BYTES { return Err(too_large()); } work.charge(n)?;
            let (name, config): (Option<Vec<u8>>, Option<Vec<u8>>) = c.query_row(&format!(
                "SELECT CASE WHEN typeof(name)='text' THEN CAST(name AS BLOB) END,
                 CASE WHEN typeof(config)='blob' THEN config END FROM {table} WHERE ntid=?1 AND ord=?2"), params![id, ord],
                |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if name.as_deref().is_none_or(|n| n.is_empty() || std::str::from_utf8(n).is_err()) { issues.push("invalid_layout_name"); }
            let valid = if phase == 2 { config.as_deref().and_then(blob::<FieldConfig>).is_some() }
                else { config.as_deref().and_then(blob::<TemplateConfig>).is_some() };
            if !valid { issues.push("invalid_layout_config"); }
        }
        4 => {
            let head = bounded_len(c, "notetypes", "name,config", id, MAX_RECORD_BYTES)?; work.charge(head)?;
            let (fields, valid_fields, field_bytes) = children(c, "fields", id, MAX_FIELDS, work)?;
            let (_, valid_templates, template_bytes) = children(c, "templates", id, MAX_TEMPLATES, work)?;
            if head + field_bytes + template_bytes > MAX_OBJECT_BYTES { return Err(too_large()); }
            if !valid_fields || !valid_templates { issues.push("invalid_note_type_layout"); }
            let (name, config): (Option<Vec<u8>>, Option<Vec<u8>>) = c.query_row(
                "SELECT CASE WHEN typeof(name)='text' THEN CAST(name AS BLOB) END,
                 CASE WHEN typeof(config)='blob' THEN config END FROM notetypes WHERE id=?1", [id],
                |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if name.as_deref().is_none_or(|n| n.is_empty() || std::str::from_utf8(n).is_err()) { issues.push("invalid_note_type_name"); }
            match config.as_deref().and_then(blob::<NotetypeConfig>) {
                None => issues.push("invalid_note_type_config"),
                Some(config) => {
                    if !matches!(config.kind, 0 | 1) { issues.push("unsupported_note_type_kind"); }
                    if config.sort_field_idx as usize >= fields { issues.push("invalid_sort_field"); }
                }
            }
        }
        5 => {
            work.charge(bounded_len(c, "decks", "name,common,kind", id, MAX_RECORD_BYTES)?)?;
            use meguri_model::proto::deck::{DeckCommon, DeckKind, DeckKindMessage};
            let (name, common, kind): (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>) = c.query_row(
                "SELECT CASE WHEN typeof(name)='text' THEN CAST(name AS BLOB) END,
                 CASE WHEN typeof(common)='blob' THEN common END, CASE WHEN typeof(kind)='blob' THEN kind END
                 FROM decks WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql_error)?;
            if name.as_deref().is_none_or(|n| n.is_empty() || std::str::from_utf8(n).is_err()) { issues.push("invalid_deck_name"); }
            match (common.as_deref().and_then(blob::<DeckCommon>), kind.as_deref().and_then(blob::<DeckKindMessage>)) {
                (Some(_), Some(kind)) => {
                    if let DeckKind::Normal(normal) = &kind.kind {
                        if !work.exists(c, "deck_config", normal.config_id)? { issues.push("missing_preset"); }
                    }
                }
                _ => issues.push("invalid_deck_config"),
            }
        }
        _ => return Err(invalid()),
    }
    Ok(issues)
}
fn check(backend: &Backend, c: &Connection, ctx: &Context, input: CheckInput) -> Result<Value> {
    let limit = input::limit(input.limit)?;
    let mut cursor = decode(backend, ctx, limit, input.cursor.as_deref())?;
    for table in TABLES.into_iter().chain(["deck_config"]) {
        table_keys(c, table, matches!(table, "fields" | "templates"))?;
    }
    name_index(c)?;
    let mut findings = Vec::new(); let mut examined = 0;
    let mut work = Work::default();
    #[cfg(not(target_arch = "wasm32"))]
    let started = Instant::now();
    let mut incomplete = false;
    'scan: while cursor.phase < 6 {
        let keys = next_keys(c, &cursor)?;
        if keys.is_empty() { cursor.phase += 1; cursor.after = None; continue; }
        for key in keys {
            if findings.len() == limit { break 'scan; }
            // Always admit one bounded candidate, guaranteeing cursor progress.
            // Reserve an entire candidate before starting. The largest candidate
            // is a note (512 KiB) plus its bounded field layout (512 KiB). This
            // conservative 1 MiB reservation prevents any page-byte overshoot.
            let stop = examined >= CHECK_CANDIDATES || work.bytes > CHECK_WORK_BYTES - 2 * MAX_OBJECT_BYTES;
            #[cfg(not(target_arch = "wasm32"))]
            let stop = stop || (examined > 0 && started.elapsed() >= Duration::from_millis(500));
            if stop { incomplete = true; break 'scan; }
            let key = key.map_err(sql_error)?;
            let issues = inspect(c, cursor.phase, key, &mut work)?;
            examined += 1; cursor.after = Some(key);
            if !issues.is_empty() {
                let keys = if matches!(cursor.phase, 2 | 3) { vec![key.0.to_string(), key.1.to_string()] } else { vec![key.0.to_string()] };
                findings.push(json!({"object":TABLES[cursor.phase as usize],"stored_key":keys,"issues":issues}));
            }
        }
    }
    let next = if cursor.phase == 6 { None } else { Some(encode(backend, &cursor)?) };
    let mut result = json!({"scope":CHECK_SCOPE,"findings":findings,"examined_rows":examined,"next_cursor":next});
    if incomplete { result["scan_incomplete"] = json!(true); }
    Ok(result)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use meguri_model::proto::{ProtoBlob, deck::{DeckCommon, DeckKind, DeckKindMessage, NormalDeck}, deck_config::DeckConfigMessage};
    use sha2::{Digest, Sha256};

    // Entirely generated schema-18 data, including opaque bytes. No source
    // collection, account, filesystem path, clock or external service needed.
    fn fixture() -> (Backend, Connection, Context) {
        let c = Connection::open_in_memory().unwrap();
        crate::collection::unicase::register(&c).unwrap();
        c.execute_batch(include_str!("../schema.sql")).unwrap();
        c.execute("INSERT INTO col VALUES(1,1,2,3,18,0,4,0,'{}','{}','{}','{}','{}')", []).unwrap();
        let config = ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned();
        c.execute("INSERT INTO notetypes VALUES(10,'Synthetic',12,3,?1)", [config]).unwrap();
        let field = ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned();
        for (ord, name) in [(0, "A"), (1, "B")] {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,?3)", params![ord, name, field]).unwrap();
        }
        let mut template = TemplateConfig::default(); template.q_format = "{{A}}".into(); template.a_format = "{{B}}".into();
        let template = ProtoBlob::new(template).to_bytes().into_owned();
        c.execute("INSERT INTO templates VALUES(10,0,'One',0,0,?1)", [template]).unwrap();
        let preset = ProtoBlob::new(DeckConfigMessage::default()).to_bytes().into_owned();
        c.execute("INSERT INTO deck_config VALUES(1,'Preset',0,0,?1)", [preset]).unwrap();
        let common = ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
        let mut normal = NormalDeck::default(); normal.config_id = 1;
        let kind = ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
        c.execute("INSERT INTO decks VALUES(1,'Synthetic deck',0,0,?1,?2)", params![common, kind]).unwrap();
        (Backend::new([73; 32]), c, Context { account: "generated-account".into(), publication: "generated-publication".into() })
    }
    fn draft(front: &str, back: &str) -> Value {
        json!({"draft":{"name":"Proposal","kind":"normal","fields":["A","B"],"sort_field":0,
            "templates":[{"name":"One","front":front,"back":back}]}})
    }
    fn note(c: &Connection, id: i64, mid: i64, fields: &str) {
        c.execute("INSERT INTO notes VALUES(?1,'generated-guid',?2,0,0,'',?3,'',0,0,'opaque-note-data')", params![id, mid, fields]).unwrap();
    }
    fn card(c: &Connection, id: i64, nid: i64, did: i64, ord: i64, odid: i64) {
        c.execute("INSERT INTO cards VALUES(?1,?2,?3,?4,0,0,0,0,1,0,0,0,0,0,0,?5,0,'opaque-card-data')", params![id, nid, did, ord, odid]).unwrap();
    }
    fn call(b: &Backend, c: &Connection, ctx: &Context, tool: &str, args: Value) -> Value { query(b, c, ctx, tool, &args).unwrap() }
    fn codes(value: &Value) -> Vec<&str> {
        value["issues"].as_array().unwrap().iter().map(|i| i["code"].as_str().unwrap()).collect()
    }
    fn digest(c: &Connection) -> [u8; 32] {
        let mut hash = Sha256::new();
        for (table, order) in [("col","id"),("notes","id"),("cards","id"),("revlog","id"),("graves","oid,type"),
            ("deck_config","id"),("config","key"),("tags","tag"),("fields","ntid,ord"),("templates","ntid,ord"),
            ("notetypes","id"),("decks","id")] {
            hash.update(table.as_bytes());
            let mut q = c.prepare(&format!("SELECT * FROM {table} ORDER BY {order}")).unwrap();
            let columns = q.column_count(); let mut rows = q.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                hash.update([0xff]);
                for column in 0..columns { super::super::tokens::hash_value(&mut hash, row.get_ref(column).unwrap()); }
            }
        }
        hash.finalize().into()
    }

    #[test]
    fn strict_shapes_nulls_types_ids_and_raw_duplicate_members() {
        let (b,c,ctx) = fixture();
        for args in [json!(null), json!(false), json!(20), json!(""), json!([]), json!([20]), json!([20,"cursor"]),
            json!({"repair":true}), json!({"limit":null}), json!({"limit":0}),
            json!({"limit":51}), json!({"limit":1.0}), json!({"limit":"20"}), json!({"cursor":null}), json!({"cursor":""})] {
            assert_eq!(query(&b,&c,&ctx,"check_collection",&args).unwrap_err().code,"invalid_input");
        }
        for mutate in 0..14 {
            let mut args = draft("{{A}}", "{{B}}");
            match mutate {
                0 => args["extra"] = json!(0),
                1 => args["draft"]["extra"] = json!(0),
                2 => args["draft"]["templates"][0]["extra"] = json!(0),
                3 => args["draft"]["css"] = Value::Null,
                4 => args["draft"]["kind"] = json!(0),
                5 => args["draft"]["sort_field"] = json!(-1),
                6 => args["note_type_id"] = json!(9007199254740993_i64),
                7 => args["note_type_id"] = json!("9223372036854775808"),
                8 => args["note_type_id"] = json!("0"),
                9 => args["draft"]["fields"] = json!([null]),
                // Struct derives accept these positional forms unless the
                // published object schema is checked before deserialization.
                10 => args = json!([args["draft"].clone()]),
                11 => args["draft"] = json!(["X","normal",["A"],0,[{"name":"One","front":"{{A}}","back":""}],""]),
                12 => args["draft"]["templates"][0] = json!(["One","{{A}}",""]),
                _ => args["draft"]["templates"][0] = json!([]),
            }
            assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"invalid_input", "{args}");
        }
        assert!(Backend::parse::<CheckInput>(br#"{"limit":1,"limit":2}"#).is_err());
        assert!(Backend::parse::<ValidateInput>(br#"{"draft":{"name":"X","kind":"normal","fields":["A"],"sort_field":0,"templates":[{"name":"X","front":"{{A}}","front":"{{B}}","back":""}]}}"#).is_err());
        assert!(Backend::parse::<ValidateInput>(br#"{"draft":{"name":"X","name":"Y","kind":"normal","fields":[],"sort_field":0,"templates":[]}}"#).is_err());
        assert_eq!(query(&b,&c,&ctx,"repair_collection",&json!({})).unwrap_err().code,"invalid_input");
    }

    #[test]
    fn save_normalization_live_name_uniqueness_and_self_exclusion() {
        let (b,c,ctx) = fixture();
        let mut args = draft("{{Front}}", "{{STRASSE+}}");
        args["draft"]["name"] = json!("Syn\"thetic");
        args["draft"]["fields"] = json!(["  # /^ Fr:o{n}t\"", "Straße", "STRASSE", "e\u{301}"]);
        args["draft"]["sort_field"] = json!(255);
        let result = call(&b,&c,&ctx,"validate_note_type",args.clone());
        assert_eq!(result["valid"],true);
        assert_eq!(result["draft"]["name"],"Synthetic+");
        assert_eq!(result["draft"]["fields"],json!(["Front","Straße","STRASSE+","é"]));
        assert_eq!(result["draft"]["sort_field"],3);
        args["note_type_id"] = json!("10");
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",args.clone())["draft"]["name"],"Synthetic");
        args["note_type_id"] = json!("9007199254740993");
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"not_found");
    }

    #[test]
    fn structural_refusals_do_not_become_template_findings() {
        let (b,c,ctx) = fixture();
        for key in ["name", "fields", "templates"] {
            let mut args = draft("{{Unknown}}", "{{/A}}");
            args["draft"][key] = if key == "name" {json!("\"\"")} else {json!([])};
            let result = call(&b,&c,&ctx,"validate_note_type",args);
            assert_eq!(codes(&result),["invalid_notetype"]); assert_eq!(result["valid"],false);
        }
        let mut args = draft("{{A}}", ""); args["draft"]["fields"] = json!(["::"]);
        assert_eq!(codes(&call(&b,&c,&ctx,"validate_note_type",args)),["invalid_notetype"]);
    }

    #[test]
    fn validation_reports_all_v4_issues_in_order_with_positions_and_sides() {
        let (b,c,ctx) = fixture(); let mut args = draft("", "");
        args["draft"]["kind"] = json!("cloze");
        args["draft"]["templates"] = json!([
            {"name":"One","front":"{{Missing}}","back":""},
            {"name":"Two","front":"{{Missing}}","back":""},
            {"name":"Three","front":"{{A}}","back":"{{#B}}"},
            {"name":"Four","front":"<!--{{A}}-->","back":""}]);
        let result = call(&b,&c,&ctx,"validate_note_type",args);
        assert_eq!(codes(&result),["duplicate_front","unknown_field","unknown_field","template_parse_error","no_front_field","missing_cloze"]);
        assert_eq!(result["issues"][0],json!({"code":"duplicate_front","template":1,"side":"front","earlier_template":0}));
        assert_eq!(result["issues"][1],json!({"code":"unknown_field","template":0,"side":"front","field":"Missing"}));
        assert_eq!(result["issues"][3]["side"],"back");
    }

    #[test]
    fn template_analysis_vectors_cover_exact_token_and_reference_rules() {
        let (b,c,ctx) = fixture();
        for (front, back, expected) in [
            ("{{A}}", "{{FrontSide}}", None),
            ("{{}}", "", None),
            ("{{#Tags}}x{{/Tags}}", "", None),
            ("{{^A}}x{{/A}}", "", None),
            ("{{#c+4294967295}}x{{/c+4294967295}}", "", Some("no_front_field")),
            ("{{#c4294967296}}x{{/c4294967296}}", "", Some("unknown_field")),
            ("{{A}}", "{{a}}", Some("unknown_field")),
            ("{{A}}", "{{text: A}}", Some("unknown_field")),
            ("{{A}}", "{{Unknown}}{{#B}}", Some("template_parse_error")),
            ("<!-- {{#A}} -->{{A}}", "", None),
            ("<!-- {{A}}", "", None),
            ("{{A", "", Some("no_front_field")),
            ("{{A <!-- }} -->", "", Some("unknown_field")),
            ("\u{3000}{{=<% %>=}}{{=<% %>=}}<%A%>", "", None),
            ("{{=<%  %>=}}{{A}}", "", Some("unknown_field")),
            ("{{#A}}{{^B}}{{A}}{{/B}}{{/A}}", "", None),
            ("{{#A}}{{#B}}{{/A}}{{/B}}", "", Some("template_parse_error")),
            ("{{#}}", "", Some("unknown_field")),
        ] {
            let result = call(&b,&c,&ctx,"validate_note_type",draft(front,back));
            assert_eq!(codes(&result).first().copied(),expected,"{front:?} / {back:?}");
        }
        let mut args = draft("{{text:cloze:A}}", "{{cloze:text:A}}"); args["draft"]["kind"] = json!("cloze");
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",args)["valid"],true);
        assert!(card_special("{{{Card}}}"));
        let mut args = draft("{{A}}<!-- {{ Card }} -->", "");
        let t = args["draft"]["templates"][0].clone(); args["draft"]["templates"].as_array_mut().unwrap().push(t);
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",args)["valid"],true);
    }

    #[test]
    fn relationship_findings_preserve_large_and_damaged_keys_without_false_history_orphans() {
        let (b,c,ctx) = fixture();
        note(&c,-2,999,"one"); note(&c,9007199254740993,10,"one");
        card(&c,30,999,44,0,55); card(&c,31,9007199254740993,1,7,0);
        c.execute("INSERT INTO fields VALUES(777,-1,'Orphan',x'ff')",[]).unwrap();
        // Deleted-card review history is valid and must never be called orphaned.
        c.execute("INSERT INTO revlog VALUES(1,123456,0,3,1,1,0,12,1)",[]).unwrap();
        let result = call(&b,&c,&ctx,"check_collection",json!({}));
        let rows = result["findings"].as_array().unwrap();
        assert_eq!(rows.len(),5); assert!(result["next_cursor"].is_null());
        assert_eq!(rows[0]["stored_key"],json!(["-2"]));
        assert_eq!(rows[0]["issues"],json!(["invalid_identity","missing_note_type"]));
        assert_eq!(rows[1]["stored_key"],json!(["9007199254740993"]));
        assert_eq!(rows[1]["issues"],json!(["field_count_mismatch"]));
        assert_eq!(rows[2]["issues"],json!(["missing_note","missing_current_deck","missing_home_deck"]));
        assert_eq!(rows[3]["issues"],json!(["missing_template"]));
        assert_eq!(rows[4]["stored_key"],json!(["777","-1"]));
        assert_eq!(rows[4]["issues"],json!(["invalid_layout_ordinal","orphan_layout_child","invalid_layout_config"]));
    }

    #[test]
    fn bounded_sparse_pages_progress_and_do_not_skip_unreturned_findings() {
        let (b,c,ctx) = fixture();
        let ordinary = CHECK_CANDIDATES as i64 + 250;
        for id in 1..=ordinary { note(&c,id,10,"a\u{1f}b"); }
        for id in ordinary+1..=ordinary+4 { note(&c,id,999,"orphan"); }
        let mut args = json!({"limit":1}); let mut found = Vec::new(); let mut cursors = BTreeSet::new(); let mut limited = false;
        for _ in 0..20 {
            let page = call(&b,&c,&ctx,"check_collection",args.clone());
            assert!(page["examined_rows"].as_u64().unwrap() <= CHECK_CANDIDATES as u64);
            limited |= page["scan_incomplete"] == true;
            for row in page["findings"].as_array().unwrap() { found.push(row["stored_key"][0].as_str().unwrap().to_owned()); }
            if page["next_cursor"].is_null() { break; }
            assert!(cursors.insert(page["next_cursor"].as_str().unwrap().to_owned()));
            args["cursor"] = page["next_cursor"].clone();
        }
        assert!(limited); assert_eq!(found,(ordinary+1..=ordinary+4).map(|id| id.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn cursors_bind_account_publication_limit_and_signature() {
        let (b,c,ctx) = fixture();
        note(&c,1,999,"one"); note(&c,2,999,"two");
        let first = call(&b,&c,&ctx,"check_collection",json!({"limit":1}));
        let token = first["next_cursor"].as_str().unwrap();
        for other in [Context { account:"other".into(),publication:ctx.publication.clone() },
            Context { account:ctx.account.clone(),publication:"replaced".into() }] {
            assert_eq!(query(&b,&c,&other,"check_collection",&json!({"limit":1,"cursor":token})).unwrap_err().code,"conflict");
        }
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({"limit":2,"cursor":token})).unwrap_err().code,"invalid_input");
        let mut tampered = token.as_bytes().to_vec(); tampered[0] = if tampered[0] == b'A' {b'B'} else {b'A'};
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({"limit":1,"cursor":String::from_utf8(tampered).unwrap()})).unwrap_err().code,"invalid_input");
        let next = call(&b,&c,&ctx,"check_collection",json!({"limit":1,"cursor":token}));
        assert_eq!(next["findings"][0]["stored_key"],json!(["2"]));
    }

    #[test]
    fn reads_leave_all_persisted_values_and_stamps_unchanged() {
        let (b,c,ctx) = fixture(); note(&c,100,10,"a\u{1f}b"); card(&c,200,100,1,0,0);
        c.execute("INSERT INTO config VALUES('unknown',7,8,x'00ff010203')",[]).unwrap();
        c.execute("INSERT INTO tags VALUES('Synthetic',4,1,x'0801')",[]).unwrap();
        c.execute("INSERT INTO graves VALUES(900,1,4)",[]).unwrap();
        let before = digest(&c); let changes = c.total_changes();
        c.pragma_update(None,"query_only",true).unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"],json!([])); assert!(page["next_cursor"].is_null());
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",draft("{{A}}", "{{B}}"))["valid"],true);
        assert_eq!(digest(&c),before); assert_eq!(c.total_changes(),changes);
    }

    #[test]
    fn size_and_item_caps_fail_closed_and_work_bytes_produce_continuations() {
        let (b,c,ctx) = fixture();
        let mut args = draft("{{A}}", ""); args["draft"]["fields"] = json!(vec!["A"; MAX_FIELDS+1]);
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"invalid_input");
        let mut args = draft("{{A}}", ""); args["draft"]["css"] = json!("x".repeat(MAX_RECORD_BYTES));
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"result_too_large");
        note(&c,1,10,&"x".repeat(MAX_RECORD_BYTES+1));
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({})).unwrap_err().code,"result_too_large");
        c.execute("DELETE FROM notes",[]).unwrap();
        let text = format!("{}\u{1f}b", "x".repeat(100_000));
        let count = CHECK_WORK_BYTES / 100_000 + 5;
        for id in 1..=count { note(&c,id as i64,10,&text); }
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["scan_incomplete"],true); assert!(page["next_cursor"].is_string());
        assert!(page["examined_rows"].as_u64().unwrap() < count as u64);
        assert_eq!(page["findings"],json!([]));
        assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
    }

    #[test]
    #[cfg(meguri_native_server)]
    fn generated_ordinary_notes_and_cards_scan_thousands_per_page() {
        let (b,c,ctx) = fixture();
        note(&c,1,10,"a\u{1f}b"); card(&c,1,1,1,0,0);
        c.execute_batch("WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<6000)
            INSERT INTO notes SELECT n.id,guid,mid,mod,usn,tags,flds,sfld,csum,flags,data FROM n CROSS JOIN notes WHERE notes.id=1;
            WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<6000)
            INSERT INTO cards SELECT n.id,n.id,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM n CROSS JOIN cards WHERE cards.id=1").unwrap();
        // A substantial shared config must be decoded once, not once per card.
        let mut config=NotetypeConfig::default(); config.css="x".repeat(60_000);
        c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        c.pragma_update(None,"query_only",true).unwrap();
        let before=c.total_changes();
        let mut args=json!({}); let mut total=0; let mut finished=false;
        let mut largest=0;
        for _ in 0..30 {
            let page=call(&b,&c,&ctx,"check_collection",args.clone());
            let examined=page["examined_rows"].as_u64().unwrap();
            total+=examined; largest=largest.max(examined);
            assert!(examined<=CHECK_CANDIDATES as u64);
            assert_eq!(page["findings"],json!([]));
            assert!(Backend::result_json(&page).unwrap().len()<=MAX_RESULT_BYTES);
            if page["next_cursor"].is_null() {finished=true;break;}
            assert_eq!(page["scan_incomplete"],true);
            args["cursor"]=page["next_cursor"].clone();
        }
        assert!(finished); assert_eq!(total,12_005);
        assert!(largest>=2000,"ordinary pages must examine thousands of rows: {largest}");
        assert_eq!(c.total_changes(),before);
    }

    #[test]
    fn cached_layouts_still_enforce_combined_object_size_and_item_caps() {
        let (b,c,ctx)=fixture(); note(&c,1,10,"a\u{1f}b");
        // Each child array fits alone, but their aggregate plus the header does
        // not. Cached children must not make the aggregate appear free.
        c.execute("UPDATE fields SET name=?1||ord",["f".repeat(120_000)]).unwrap();
        c.execute("UPDATE templates SET name=?1",["t".repeat(120_000)]).unwrap();
        c.execute("INSERT INTO templates SELECT ntid,1,name||'2',mtime_secs,usn,config FROM templates",[]).unwrap();
        let mut config=NotetypeConfig::default(); config.css="x".repeat(60_000);
        c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        // Inspect only the note/card first to warm both child summaries. The
        // aggregate check must remain independent of bytes charged on misses.
        card(&c,1,1,1,0,0);
        let mut work=Work::default();
        inspect(&c,0,(1,0),&mut work).unwrap();
        inspect(&c,1,(1,0),&mut work).unwrap();
        assert_eq!(inspect(&c,4,(10,0),&mut work).unwrap_err().code,"result_too_large");
        c.execute("DELETE FROM fields",[]).unwrap();
        for ord in 0..=MAX_FIELDS {
            c.execute("INSERT INTO fields VALUES(10,?1,?2,x'')",params![ord as i64,format!("Generated {ord}")]).unwrap();
        }
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({})).unwrap_err().code,"result_too_large");
    }

    #[test]
    fn competing_openers_and_unterminated_tokens_preserve_linear_analysis() {
        // Both adversarial forms used to rescan nearly the whole suffix for
        // the losing token's closer on every iteration. Stay within 128 KiB.
        for count in [1, 100, 10_000] {
            let comments = format!("{} }}}}", "<!-- {{ -->".repeat(count));
            assert!(comments.len() <= MAX_RECORD_BYTES);
            let result = analyze(&comments);
            assert!(result.references.is_empty());
            assert!(!result.error);
            let tags = format!("{} -->", "{{ <!-- }}".repeat(count));
            assert!(tags.len() <= MAX_RECORD_BYTES);
            let result = analyze(&tags);
            assert_eq!(result.references, vec!["<!--"; count]);
            assert!(!result.error);
            assert!(analyze(&"<!-- {{ ".repeat(count)).references.is_empty());
        }
        let (b,c,ctx) = fixture();
        for bad in ["{{/A}}", "{{#A}}{{/B}}"] {
            for side in ["front", "back"] {
                let mut args = draft("{{cloze:A}}", "{{cloze:B}}");
                args["draft"]["kind"] = json!("cloze");
                args["draft"]["templates"][0][side] = json!(format!("{bad}{{{{cloze:A}}}}"));
                let result = call(&b,&c,&ctx,"validate_note_type",args);
                assert_eq!(result["issues"],json!([{"code":"template_parse_error","template":0,"side":side}]));
            }
        }
        let mut args = draft("{{cloze:A}}", "{{B}}");
        args["draft"]["kind"] = json!("cloze");
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",args)["issues"],
            json!([{"code":"missing_cloze","template":0,"side":"back"}]));
    }

    #[test]
    fn raw_note_budget_allows_duplicated_sort_text_but_caps_content_and_raw_bytes() {
        let (b,c,ctx) = fixture();
        let first = "x".repeat(70 * 1024);
        note(&c,1,10,&format!("{first}\u{1f}b"));
        c.execute("UPDATE notes SET sfld=?1 WHERE id=1", [&first]).unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"],json!([]));
        assert!(page["next_cursor"].is_null());
        c.execute("UPDATE notes SET tags=?1 WHERE id=1", ["t".repeat(MAX_RECORD_BYTES-first.len())]).unwrap();
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({})).unwrap_err().code,"result_too_large");
        c.execute("UPDATE notes SET tags='',data=?1 WHERE id=1", ["d".repeat(MAX_OBJECT_BYTES)]).unwrap();
        assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({})).unwrap_err().code,"result_too_large");
    }

    #[test]
    fn schema_and_index_shapes_fail_closed_before_scanning_records() {
        for sql in [
            "DROP INDEX idx_notetypes_name",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name COLLATE BINARY)",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name COLLATE NOCASE)",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name) WHERE id>0",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(lower(name))",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name,id)",
            "DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name DESC)",
            "DROP TABLE notetypes; CREATE TABLE notetypes(id INTEGER, name TEXT, config BLOB); CREATE INDEX idx_notetypes_name ON notetypes(name COLLATE unicase)",
        ] {
            let (b,c,ctx) = fixture();
            c.execute_batch(sql).unwrap();
            for (tool,args) in [("check_collection",json!({})), ("validate_note_type",draft("{{A}}",""))] {
                assert_eq!(query(&b,&c,&ctx,tool,&args).unwrap_err().code,"unsupported_collection","{sql}");
            }
        }
        for sql in [
            "DROP TABLE notes; CREATE TABLE notes(id INTEGER, mid INTEGER, flds TEXT)",
            "DROP TABLE notes; CREATE TABLE notes(id BIGINT PRIMARY KEY)",
            "DROP TABLE cards; CREATE TABLE cards(id INTEGER PRIMARY KEY DESC)",
            "DROP TABLE decks; CREATE TABLE decks(id INTEGER PRIMARY KEY) WITHOUT ROWID",
            "DROP TABLE deck_config; CREATE TABLE deck_config(id INTEGER, name TEXT)",
            "ALTER TABLE notes RENAME TO displaced; CREATE VIEW notes AS SELECT * FROM displaced",
            "DROP TABLE fields; CREATE TABLE fields(ntid INTEGER,ord INTEGER,PRIMARY KEY(ord,ntid)) WITHOUT ROWID",
            "DROP TABLE templates; CREATE TABLE templates(ntid INTEGER,ord INTEGER,PRIMARY KEY(ntid,ord))",
            "DROP TABLE fields; CREATE TABLE fields(ntid INTEGER,ord INTEGER,PRIMARY KEY(ntid,ord DESC)) WITHOUT ROWID",
            "DROP TABLE fields; CREATE TABLE fields(ntid INTEGER,ord INTEGER,PRIMARY KEY(ntid COLLATE NOCASE,ord)) WITHOUT ROWID",
        ] {
            let (b,c,ctx) = fixture();
            c.execute_batch(sql).unwrap();
            assert_eq!(query(&b,&c,&ctx,"check_collection",&json!({})).unwrap_err().code,"unsupported_collection","{sql}");
        }
    }

    #[test]
    fn live_name_collision_excludes_self_and_bounds_deduplication_and_name_growth() {
        let (b,c,ctx) = fixture();
        // A nonunique but otherwise usable name index still bounds a lookup
        // to at most the edited row and one other collision.
        c.execute_batch("DROP INDEX idx_notetypes_name; CREATE INDEX idx_notetypes_name ON notetypes(name)").unwrap();
        c.execute("INSERT INTO notetypes SELECT 11,'SYNTHETIC',mtime_secs,usn,config FROM notetypes WHERE id=10",[]).unwrap();
        let mut args = draft("{{A}}", "{{B}}");
        args["draft"]["name"] = json!("Synthetic"); args["note_type_id"] = json!("10");
        assert_eq!(call(&b,&c,&ctx,"validate_note_type",args)["draft"]["name"],"Synthetic+");
        let mut args = draft("{{A}}", "{{B}}");
        args["draft"]["templates"] = json!([
            {"name":"Straße","front":"{{A}}","back":""},
            {"name":"STRASSE","front":"{{B}}","back":""},
            {"name":"STRASSE+","front":"{{A}}{{B}}","back":""}]);
        let result = call(&b,&c,&ctx,"validate_note_type",args);
        assert_eq!(result["valid"],true);
        let names: Vec<_> = result["draft"]["templates"].as_array().unwrap().iter().map(|t|t["name"].as_str().unwrap()).collect();
        assert_eq!(names,["Straße","STRASSE+","STRASSE++"]);
        let long = "n".repeat(MAX_NAME);
        c.execute("INSERT INTO notetypes SELECT 12,?1,mtime_secs,usn,config FROM notetypes WHERE id=10",[&long]).unwrap();
        let mut args = draft("{{A}}", ""); args["draft"]["name"] = json!(long);
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"result_too_large");
        args["draft"]["name"] = json!("n".repeat(MAX_NAME+1));
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"invalid_input");
        let mut args = draft("{{A}}", ""); args["draft"]["name"] = json!("Chain");
        for n in 0..MAX_CANDIDATES {
            c.execute("INSERT INTO notetypes SELECT ?1,?2,mtime_secs,usn,config FROM notetypes WHERE id=10",
                params![1000+n as i64, format!("Chain{}", "+".repeat(n))]).unwrap();
        }
        assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"result_too_large");
        // Normalization can grow a maximum-length field/template name too.
        for part in ["fields", "templates"] {
            let mut args = draft("{{A}}", "");
            if part == "fields" { args["draft"][part] = json!(["f".repeat(MAX_NAME),"f".repeat(MAX_NAME)]); }
            else { args["draft"][part] = json!([
                {"name":"t".repeat(MAX_NAME),"front":"{{A}}","back":""},
                {"name":"t".repeat(MAX_NAME),"front":"{{B}}","back":""}]); }
            assert_eq!(query(&b,&c,&ctx,"validate_note_type",&args).unwrap_err().code,"result_too_large");
        }
    }

    #[test]
    fn compound_keys_page_through_layouts_note_types_and_decks_without_skips() {
        let (b,c,ctx) = fixture();
        c.execute_batch("UPDATE fields SET name='',config=x'ff' WHERE ord=0;
            INSERT INTO fields VALUES(9,4294967296,'Orphan',x'');
            INSERT INTO fields VALUES(11,0,'Later orphan',x'');
            UPDATE templates SET ord=2,name='',config=x'ff';
            INSERT INTO templates VALUES(9,-1,'Orphan',0,0,x'');
            INSERT INTO templates VALUES(11,0,'Later orphan',0,0,x'');
            UPDATE notetypes SET name='';
            UPDATE decks SET name=''").unwrap();
        let mut args = json!({"limit":1});
        let mut actual = Vec::new(); let mut finished = false;
        for _ in 0..20 {
            let page = call(&b,&c,&ctx,"check_collection",args.clone());
            for finding in page["findings"].as_array().unwrap() { actual.push(finding.clone()); }
            if page["next_cursor"].is_null() { finished = true; break; }
            args["cursor"] = page["next_cursor"].clone();
        }
        assert!(finished);
        let keys: Vec<_> = actual.iter().map(|f| (f["object"].clone(),f["stored_key"].clone())).collect();
        assert_eq!(keys, vec![
            (json!("fields"),json!(["9","4294967296"])), (json!("fields"),json!(["10","0"])),
            (json!("fields"),json!(["11","0"])), (json!("templates"),json!(["9","-1"])),
            (json!("templates"),json!(["10","2"])), (json!("templates"),json!(["11","0"])),
            (json!("notetypes"),json!(["10"])), (json!("decks"),json!(["1"]))]);
        assert_eq!(actual[0]["issues"],json!(["invalid_layout_ordinal","orphan_layout_child"]));
        assert_eq!(actual[4]["issues"],json!(["invalid_layout_name","invalid_layout_config"]));
        assert_eq!(actual[6]["issues"],json!(["invalid_note_type_layout","invalid_note_type_name"]));
        assert_eq!(actual[7]["issues"],json!(["invalid_deck_name"]));
    }

    #[test]
    fn template_positions_use_counts_and_cloze_cards_keep_their_exemption() {
        let (b,c,ctx) = fixture();
        note(&c,1,10,"a\u{1f}b");
        c.execute("UPDATE templates SET ord=7",[]).unwrap();
        card(&c,20,1,1,0,0); card(&c,21,1,1,7,0); card(&c,22,1,1,30001,0);
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"],json!([
            {"object":"cards","stored_key":["21"],"issues":["missing_template"]},
            {"object":"cards","stored_key":["22"],"issues":["missing_template","invalid_template_ordinal"]},
            {"object":"notetypes","stored_key":["10"],"issues":["invalid_note_type_layout"]}]));
        let mut config = NotetypeConfig::default(); config.kind = 1;
        c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"][0],json!({"object":"cards","stored_key":["22"],"issues":["invalid_template_ordinal"]}));
        assert_eq!(page["findings"].as_array().unwrap().len(),2);
    }

    #[test]
    fn stored_configuration_findings_cover_templates_note_types_and_decks() {
        let (b,c,ctx) = fixture();
        c.execute("UPDATE templates SET name=CAST(x'ff' AS TEXT),config=x'ff'",[]).unwrap();
        let mut config = NotetypeConfig::default(); config.kind = 7; config.sort_field_idx = 9;
        c.execute("UPDATE notetypes SET config=?1",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        c.execute("DELETE FROM deck_config",[]).unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"],json!([
            {"object":"templates","stored_key":["10","0"],"issues":["invalid_layout_name","invalid_layout_config"]},
            {"object":"notetypes","stored_key":["10"],"issues":["unsupported_note_type_kind","invalid_sort_field"]},
            {"object":"decks","stored_key":["1"],"issues":["missing_preset"]}]));
        c.execute("UPDATE notetypes SET config=x'ff'",[]).unwrap();
        c.execute("UPDATE decks SET common=x'ff'",[]).unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"][1]["issues"],json!(["invalid_note_type_config"]));
        assert_eq!(page["findings"][2]["issues"],json!(["invalid_deck_config"]));
    }

    #[test]
    fn corrupt_storage_classes_are_findings_and_continuations_keep_progressing() {
        let (b,c,ctx) = fixture();
        c.execute_batch("DROP TABLE notes;
            CREATE TABLE notes(id INTEGER PRIMARY KEY,guid TEXT,mid INTEGER,mod INTEGER,usn INTEGER,
                tags TEXT,flds,sfld,csum INTEGER,flags INTEGER,data TEXT)").unwrap();
        for id in 1..=4 { note(&c,id,10,"a\u{1f}b"); }
        card(&c,20,1,1,0,0); card(&c,21,2,1,0,0);
        c.execute_batch("UPDATE notes SET flds=x'611f62' WHERE id=1;
            UPDATE notes SET flds=CAST(x'61ff1f62' AS TEXT) WHERE id=2;
            UPDATE notes SET mid=x'3130' WHERE id=3;
            UPDATE notes SET flds=123 WHERE id=4;
            UPDATE cards SET nid=x'31',did=1.5,odid='broken',ord=x'30' WHERE id=20;
            UPDATE fields SET name=x'41',config=0 WHERE ord=0;
            UPDATE templates SET name=x'4f6e65',config='' WHERE ord=0;
            UPDATE notetypes SET name=x'53796e746865746963',config='';
            UPDATE decks SET name=x'4465636b',common='',kind=0").unwrap();
        let mut args = json!({"limit":1}); let mut actual = Vec::new(); let mut finished = false;
        for _ in 0..30 {
            let page = call(&b,&c,&ctx,"check_collection",args.clone());
            actual.extend(page["findings"].as_array().unwrap().iter().cloned());
            if page["next_cursor"].is_null() { finished = true; break; }
            args["cursor"] = page["next_cursor"].clone();
        }
        assert!(finished);
        assert_eq!(actual,json!([
            {"object":"notes","stored_key":["1"],"issues":["invalid_field_utf8"]},
            {"object":"notes","stored_key":["2"],"issues":["invalid_field_utf8"]},
            {"object":"notes","stored_key":["3"],"issues":["invalid_note_type_reference"]},
            {"object":"notes","stored_key":["4"],"issues":["invalid_field_utf8"]},
            {"object":"cards","stored_key":["20"],"issues":["invalid_card_reference","invalid_template_ordinal"]},
            {"object":"fields","stored_key":["10","0"],"issues":["invalid_layout_name","invalid_layout_config"]},
            {"object":"templates","stored_key":["10","0"],"issues":["invalid_layout_name","invalid_layout_config"]},
            {"object":"notetypes","stored_key":["10"],"issues":["invalid_note_type_name","invalid_note_type_config"]},
            {"object":"decks","stored_key":["1"],"issues":["invalid_deck_name","invalid_deck_config"]}
        ]).as_array().unwrap().to_vec());
    }

    #[test]
    fn nullable_corrupt_payloads_do_not_abort_candidate_or_child_reads() {
        let (b,c,ctx) = fixture();
        // Recreate only payload nullability, retaining the indexed key shapes.
        c.execute_batch("ALTER TABLE fields RENAME TO old_fields;
            CREATE TABLE fields(ntid INTEGER NOT NULL,ord INTEGER NOT NULL,name TEXT,config BLOB,PRIMARY KEY(ntid,ord)) WITHOUT ROWID;
            INSERT INTO fields SELECT * FROM old_fields; DROP TABLE old_fields;
            UPDATE fields SET name=NULL,config=NULL WHERE ord=0;
            ALTER TABLE templates RENAME TO old_templates;
            CREATE TABLE templates(ntid INTEGER NOT NULL,ord INTEGER NOT NULL,name TEXT,mtime_secs INTEGER,usn INTEGER,config BLOB,PRIMARY KEY(ntid,ord)) WITHOUT ROWID;
            INSERT INTO templates SELECT * FROM old_templates; DROP TABLE old_templates;
            UPDATE templates SET name=NULL,config=NULL;
            ALTER TABLE notetypes RENAME TO old_notetypes;
            CREATE TABLE notetypes(id INTEGER PRIMARY KEY,name TEXT COLLATE unicase,mtime_secs INTEGER,usn INTEGER,config BLOB);
            INSERT INTO notetypes SELECT * FROM old_notetypes; DROP TABLE old_notetypes;
            CREATE INDEX idx_notetypes_name ON notetypes(name);
            UPDATE notetypes SET name=NULL,config=NULL;
            ALTER TABLE decks RENAME TO old_decks;
            CREATE TABLE decks(id INTEGER PRIMARY KEY,name TEXT,mtime_secs INTEGER,usn INTEGER,common BLOB,kind BLOB);
            INSERT INTO decks SELECT * FROM old_decks; DROP TABLE old_decks;
            UPDATE decks SET name=NULL,common=NULL,kind=NULL;
            DROP TABLE notes;
            CREATE TABLE notes(id INTEGER PRIMARY KEY,guid TEXT,mid,mod INTEGER,usn INTEGER,
                tags TEXT,flds,sfld,csum INTEGER,flags INTEGER,data TEXT);
            DROP TABLE cards;
            CREATE TABLE cards(id INTEGER PRIMARY KEY,nid,did,ord,mod,usn,type,queue,due,ivl,
                factor,reps,lapses,left,odue,odid,flags,data)").unwrap();
        note(&c,1,10,"a\u{1f}b"); card(&c,2,1,1,0,0);
        note(&c,3,10,"a\u{1f}b"); card(&c,4,3,1,0,0);
        c.execute_batch("UPDATE notes SET mid=NULL,flds=NULL,tags=NULL WHERE id=3;
            UPDATE cards SET nid=NULL,did=NULL,odid=NULL,ord=NULL WHERE id=4").unwrap();
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["findings"],json!([
            {"object":"notes","stored_key":["3"],"issues":["invalid_note_type_reference","invalid_field_utf8"]},
            {"object":"cards","stored_key":["4"],"issues":["invalid_card_reference","invalid_template_ordinal"]},
            {"object":"fields","stored_key":["10","0"],"issues":["invalid_layout_name","invalid_layout_config"]},
            {"object":"templates","stored_key":["10","0"],"issues":["invalid_layout_name","invalid_layout_config"]},
            {"object":"notetypes","stored_key":["10"],"issues":["invalid_note_type_name","invalid_note_type_config"]},
            {"object":"decks","stored_key":["1"],"issues":["invalid_deck_name","invalid_deck_config"]}]));
        assert!(page["next_cursor"].is_null());
    }

    #[test]
    fn descriptors_advertise_only_the_two_bounded_read_tools() {
        let descriptors = descriptors();
        assert_eq!(descriptors.len(),2);
        let (name,description,schema) = &descriptors[0];
        assert_eq!(*name,"check_collection");
        for text in ["Read-only", "200 candidates", "512 KiB", "scan_incomplete", "committed server data"] { assert!(description.contains(text)); }
        assert_eq!(schema["type"],"object"); assert_eq!(schema["additionalProperties"],false);
        assert_eq!(schema["properties"]["limit"]["maximum"],50);
        assert_eq!(schema["properties"]["cursor"]["maxLength"],2048);
        let (name,description,schema) = &descriptors[1];
        assert_eq!(*name,"validate_note_type");
        assert!(description.contains("128 KiB normalized draft"));
        assert_eq!(schema["required"],json!(["draft"]));
        assert_eq!(schema["properties"]["draft"]["additionalProperties"],false);
        assert_eq!(schema["properties"]["draft"]["properties"]["fields"]["maxItems"],MAX_FIELDS);
        assert_eq!(schema["properties"]["draft"]["properties"]["templates"]["maxItems"],MAX_TEMPLATES);
    }

}
