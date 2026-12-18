// SPDX-License-Identifier: MIT
//! M11 inspections. The caller owns a read snapshot and must retain the exact
//! authority/publication admission through its final authority recheck. This
//! module never installs a SQLite hook (the Worker owns its instruction budget).
use super::{Backend, Context, input, invalid, sql_error, too_large, unsupported,
    MAX_CANDIDATES, MAX_FIELDS, MAX_TEMPLATES, MAX_OBJECT_BYTES, MAX_PAGE_WORK_BYTES,
    MAX_RECORD_BYTES, MAX_REQUEST_BYTES, MAX_RESULT_BYTES, TOKEN_RESERVE};
use crate::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use meguri_model::proto::{BlobMessage, notetype::{NotetypeConfig, FieldConfig, TemplateConfig}};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;
use unicase::UniCase;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

const CHECK_SCOPE: &str = "stored_references_and_layouts_v1";
const MAX_NAME: usize = 1024;

pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let name = json!({"type":"string","maxLength":1024});
    vec![
        ("check_collection", "Read-only stored-reference and layout inspection, ordered by notes, cards, fields, templates, note types, then decks and by stored key. Returns findings (object, stored_key decimal strings, issue codes), examined_rows, scope and next_cursor; scan_incomplete appears only on a work-limited page. limit defaults to 20, maximum 50 finding records; at most 200 candidates and 2 MiB decoded work per page, with at most 256 fields and 500 templates examined per candidate. Native stops after 500 ms between point operations; Worker retains its host instruction ceiling. Single objects above 128 KiB (aggregate note types above 512 KiB) fail result_too_large. Checks note field counts, missing note types/notes/current and home decks/templates/presets, orphan layout children and invalid layout/configuration. No repair, whole-file SQLite integrity scan, scheduling audit, media check, card generation or exact totals. Findings describe committed server data, not unsent device edits.",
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
    if super::size(args)? > MAX_REQUEST_BYTES { return Err(invalid()); }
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
    // The unique name index gives bounded point lookups. Refuse rather than
    // loop through an arbitrarily large live collision chain.
    let mut available = false;
    for _ in 0..MAX_CANDIDATES {
        let other: Option<i64> = c.query_row("SELECT id FROM notetypes WHERE name=?1 COLLATE unicase", [&draft.name], |r| r.get(0))
            .optional().map_err(sql_error)?;
        if other.is_none() || other == id { available = true; break; }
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
    fn token(text: &str, from: usize, open: &str, close: &str) -> Option<(usize, usize)> {
        let start = from + text[from..].find(open)?;
        let end = start + open.len() + text[start + open.len()..].find(close)? + close.len();
        Some((start, end))
    }
    let mut tag = token(text, 0, open, close);
    let mut comment = token(text, 0, "<!--", "-->");
    let mut stack = Vec::new();
    let mut result = Analysis::default();
    while tag.is_some() || comment.is_some() {
        let is_comment = match (tag, comment) { (None, _) => true, (_, None) => false, (Some(t), Some(c)) => c.0 < t.0 };
        let end = if is_comment { comment.unwrap().1 } else {
            let (start, end) = tag.unwrap();
            let content = text[start + open.len()..end - close.len()].trim_start_matches('{').trim();
            let marker = content.as_bytes().first().copied();
            if content.len() >= 2 && matches!(marker, Some(b'#' | b'^' | b'/')) {
                let key = content[1..].trim_start();
                if marker == Some(b'/') {
                    if stack.pop() != Some(key) { result.error = true; return result; }
                } else {
                    stack.push(key);
                    if !cloze_section(key) { result.references.push(key); }
                }
            } else {
                let mut pieces = content.rsplit(':');
                result.references.push(pieces.next().unwrap_or(""));
                result.cloze |= pieces.any(|p| p == "cloze");
            }
            end
        };
        if tag.is_some_and(|t| t.0 < end) { tag = token(text, end, open, close); }
        if comment.is_some_and(|t| t.0 < end) { comment = token(text, end, "<!--", "-->"); }
    }
    result.error = !stack.is_empty();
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
            let mut found = issue("duplicate_front", position, None); found["earlier_template"] = json!(earlier); issues.push(found);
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
fn next_key(c: &Connection, cursor: &Cursor) -> Result<Option<(i64, i64)>> {
    let table = TABLES[cursor.phase as usize];
    let compound = matches!(cursor.phase, 2 | 3);
    let columns = if compound { "ntid,ord" } else { "id,0" };
    let order = if compound { "ntid,ord" } else { "id" };
    let predicate = if compound { "(ntid,ord)>(?1,?2)" } else { "id>?1" };
    let sql = format!("SELECT {columns} FROM {table} {} ORDER BY {order} LIMIT 1", if cursor.after.is_some() { format!("WHERE {predicate}") } else { String::new() });
    let mut q = c.prepare(&sql).map_err(sql_error)?;
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    match cursor.after {
        None => q.query_row([], row),
        Some((id, ord)) if compound => q.query_row(params![id, ord], row),
        Some((id, _)) => q.query_row([id], row),
    }.optional().map_err(sql_error)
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
struct Work { bytes: usize }
impl Work {
    fn charge(&mut self, n: usize) -> Result<()> {
        self.bytes = self.bytes.checked_add(n).ok_or_else(too_large)?;
        if n > MAX_OBJECT_BYTES { return Err(too_large()); } Ok(())
    }
}
fn children(c: &Connection, table: &str, id: i64, cap: usize, work: &mut Work) -> Result<(Vec<i64>, bool)> {
    let mut q = c.prepare(&format!("SELECT ord,octet_length(name)+octet_length(config) FROM {table} WHERE ntid=?1 ORDER BY ord LIMIT ?2")).map_err(sql_error)?;
    let mut rows = q.query(params![id, (cap + 1) as i64]).map_err(sql_error)?;
    let mut ords = Vec::new(); let mut bytes = 0usize;
    while let Some(r) = rows.next().map_err(sql_error)? {
        if ords.len() == cap { return Err(too_large()); }
        let n = usize::try_from(r.get::<_, i64>(1).map_err(sql_error)?).map_err(|_| too_large())?;
        bytes = bytes.checked_add(n).ok_or_else(too_large)?;
        if bytes > MAX_OBJECT_BYTES { return Err(too_large()); }
        ords.push(r.get(0).map_err(sql_error)?);
    }
    work.charge(bytes)?;
    let valid = !ords.is_empty() && ords.iter().enumerate().all(|(i, ord)| *ord == i as i64);
    Ok((ords, valid))
}
fn inspect(c: &Connection, phase: u8, key: (i64, i64), work: &mut Work) -> Result<Vec<&'static str>> {
    let (id, ord) = key; let mut issues = Vec::new();
    if id <= 0 { issues.push("invalid_identity"); }
    match phase {
        0 => {
            work.charge(bounded_len(c, "notes", "guid,tags,flds,sfld,data", id, MAX_RECORD_BYTES)?)?;
            let (mid, fields): (i64, Vec<u8>) = c.query_row("SELECT mid,CAST(flds AS BLOB) FROM notes WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if mid <= 0 { issues.push("invalid_note_type_reference"); }
            if !exists(c, "notetypes", mid)? { issues.push("missing_note_type"); }
            else {
                let (ords, _) = children(c, "fields", mid, MAX_FIELDS, work)?;
                if fields.iter().filter(|b| **b == 0x1f).count() + 1 != ords.len() { issues.push("field_count_mismatch"); }
            }
            if std::str::from_utf8(&fields).is_err() { issues.push("invalid_field_utf8"); }
        }
        1 => {
            let (nid, did, odid, ordinal): (i64, i64, i64, i64) = c.query_row("SELECT nid,did,odid,ord FROM cards WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql_error)?;
            if nid <= 0 || did <= 0 || odid < 0 { issues.push("invalid_card_reference"); }
            if !exists(c, "notes", nid)? { issues.push("missing_note"); }
            else {
                let mid: i64 = c.query_row("SELECT mid FROM notes WHERE id=?1", [nid], |r| r.get(0)).map_err(sql_error)?;
                if exists(c, "notetypes", mid)? {
                    work.charge(bounded_len(c, "notetypes", "config", mid, MAX_RECORD_BYTES)?)?;
                    let config: Vec<u8> = c.query_row("SELECT config FROM notetypes WHERE id=?1", [mid], |r| r.get(0)).map_err(sql_error)?;
                    if let Some(config) = blob::<NotetypeConfig>(&config) {
                        if config.kind == 0 {
                            let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM templates WHERE ntid=?1 AND ord=?2)", params![mid, ordinal], |r| r.get(0)).map_err(sql_error)?;
                            if !exists { issues.push("missing_template"); }
                        }
                    }
                }
            }
            if !exists(c, "decks", did)? { issues.push("missing_current_deck"); }
            if odid != 0 && !exists(c, "decks", odid)? { issues.push("missing_home_deck"); }
            if !(0..=30000).contains(&ordinal) { issues.push("invalid_template_ordinal"); }
        }
        2 | 3 => {
            if ord < 0 { issues.push("invalid_layout_ordinal"); }
            if !exists(c, "notetypes", id)? { issues.push("orphan_layout_child"); }
            let table = TABLES[phase as usize];
            let n: i64 = c.query_row(&format!("SELECT octet_length(name)+octet_length(config) FROM {table} WHERE ntid=?1 AND ord=?2"), params![id, ord], |r| r.get(0)).map_err(sql_error)?;
            let n = usize::try_from(n).map_err(|_| too_large())?;
            if n > MAX_RECORD_BYTES { return Err(too_large()); } work.charge(n)?;
            let (name, config): (Vec<u8>, Vec<u8>) = c.query_row(&format!("SELECT CAST(name AS BLOB),config FROM {table} WHERE ntid=?1 AND ord=?2"), params![id, ord], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if name.is_empty() || std::str::from_utf8(&name).is_err() { issues.push("invalid_layout_name"); }
            let valid = if phase == 2 { blob::<FieldConfig>(&config).is_some() } else { blob::<TemplateConfig>(&config).is_some() };
            if !valid { issues.push("invalid_layout_config"); }
        }
        4 => {
            let head = bounded_len(c, "notetypes", "name,config", id, MAX_RECORD_BYTES)?; work.charge(head)?;
            let start_bytes = work.bytes;
            let (fields, valid_fields) = children(c, "fields", id, MAX_FIELDS, work)?;
            let (_, valid_templates) = children(c, "templates", id, MAX_TEMPLATES, work)?;
            if head + work.bytes - start_bytes > MAX_OBJECT_BYTES { return Err(too_large()); }
            if !valid_fields || !valid_templates { issues.push("invalid_note_type_layout"); }
            let (name, config): (Vec<u8>, Vec<u8>) = c.query_row("SELECT CAST(name AS BLOB),config FROM notetypes WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql_error)?;
            if name.is_empty() || std::str::from_utf8(&name).is_err() { issues.push("invalid_note_type_name"); }
            match blob::<NotetypeConfig>(&config) {
                None => issues.push("invalid_note_type_config"),
                Some(config) => {
                    if !matches!(config.kind, 0 | 1) { issues.push("unsupported_note_type_kind"); }
                    if config.sort_field_idx as usize >= fields.len() { issues.push("invalid_sort_field"); }
                }
            }
        }
        5 => {
            work.charge(bounded_len(c, "decks", "name,common,kind", id, MAX_RECORD_BYTES)?)?;
            use meguri_model::proto::deck::{DeckCommon, DeckKind, DeckKindMessage};
            let (name, common, kind): (Vec<u8>, Vec<u8>, Vec<u8>) = c.query_row(
                "SELECT CAST(name AS BLOB),common,kind FROM decks WHERE id=?1", [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql_error)?;
            if name.is_empty() || std::str::from_utf8(&name).is_err() { issues.push("invalid_deck_name"); }
            match (blob::<DeckCommon>(&common), blob::<DeckKindMessage>(&kind)) {
                (Some(_), Some(kind)) => {
                    if let DeckKind::Normal(normal) = &kind.kind {
                        if !exists(c, "deck_config", normal.config_id)? { issues.push("missing_preset"); }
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
    let mut findings = Vec::new(); let mut examined = 0;
    let mut work = Work { bytes: 0 };
    #[cfg(not(target_arch = "wasm32"))]
    let started = Instant::now();
    let mut incomplete = false;
    while cursor.phase < 6 {
        let Some(key) = next_key(c, &cursor)? else { cursor.phase += 1; cursor.after = None; continue; };
        if findings.len() == limit { break; }
        // Always admit one bounded candidate, guaranteeing cursor progress.
        // Reserve an entire candidate before starting. The largest candidate
        // is a note (128 KiB) plus its bounded field layout (512 KiB). This
        // conservative 1 MiB reservation prevents any page-byte overshoot.
        let stop = examined >= MAX_CANDIDATES || work.bytes > MAX_PAGE_WORK_BYTES - 2 * MAX_OBJECT_BYTES;
        #[cfg(not(target_arch = "wasm32"))]
        let stop = stop || (examined > 0 && started.elapsed() >= Duration::from_millis(500));
        if stop { incomplete = true; break; }
        let issues = inspect(c, cursor.phase, key, &mut work)?;
        examined += 1; cursor.after = Some(key);
        if !issues.is_empty() {
            let keys = if matches!(cursor.phase, 2 | 3) { vec![key.0.to_string(), key.1.to_string()] } else { vec![key.0.to_string()] };
            findings.push(json!({"object":TABLES[cursor.phase as usize],"stored_key":keys,"issues":issues}));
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
        for args in [json!(null), json!([]), json!({"repair":true}), json!({"limit":null}), json!({"limit":0}),
            json!({"limit":51}), json!({"limit":1.0}), json!({"limit":"20"}), json!({"cursor":null}), json!({"cursor":""})] {
            assert_eq!(query(&b,&c,&ctx,"check_collection",&args).unwrap_err().code,"invalid_input");
        }
        for mutate in 0..10 {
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
                _ => args["draft"]["fields"] = json!([null]),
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
        assert_eq!(result["issues"][0],json!({"code":"duplicate_front","template":1,"earlier_template":0}));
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
        for id in 1..=450 { note(&c,id,10,"a\u{1f}b"); }
        for id in 451..=454 { note(&c,id,999,"orphan"); }
        let mut args = json!({"limit":1}); let mut found = Vec::new(); let mut cursors = BTreeSet::new(); let mut limited = false;
        for _ in 0..20 {
            let page = call(&b,&c,&ctx,"check_collection",args.clone());
            assert!(page["examined_rows"].as_u64().unwrap() <= MAX_CANDIDATES as u64);
            limited |= page["scan_incomplete"] == true;
            for row in page["findings"].as_array().unwrap() { found.push(row["stored_key"][0].as_str().unwrap().to_owned()); }
            if page["next_cursor"].is_null() { break; }
            assert!(cursors.insert(page["next_cursor"].as_str().unwrap().to_owned()));
            args["cursor"] = page["next_cursor"].clone();
        }
        assert!(limited); assert_eq!(found,["451","452","453","454"]);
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
        for id in 1..=30 { note(&c,id,10,&text); }
        let page = call(&b,&c,&ctx,"check_collection",json!({}));
        assert_eq!(page["scan_incomplete"],true); assert!(page["next_cursor"].is_string());
        assert!(page["examined_rows"].as_u64().unwrap() < 30);
        assert_eq!(page["findings"],json!([]));
        assert!(Backend::result_json(&page).unwrap().len() <= MAX_RESULT_BYTES);
    }
}
