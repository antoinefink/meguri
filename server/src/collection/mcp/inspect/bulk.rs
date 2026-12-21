// SPDX-License-Identifier: MIT
//! Native, read-only bulk projections and inert card audits. Write selectors
//! deliberately do not accept these additional field predicates.
use super::*;
mod limits;
pub(crate) use limits::{ScanClock, check_deadline, with_audit_progress, set_audit_progress, started as scan_started};
#[cfg(test)]
pub(crate) use limits::instruction_limit;
mod matching;
mod visible;
mod rendered;
mod audit;
mod report;
mod audit_schema;
pub(crate) fn audit(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _clock = ScanClock::new();
    let mut result = audit::audit(backend, c, ctx, args)?;
    super::super::card_search::attach_deck_warnings(c, args, &mut result).map_err(with_audit_progress)?;
    Ok(result)
}
pub(crate) use audit_schema::validate_audit_arguments;
mod output;
use meguri_model::notetype::Notetype;
use std::{
    collections::BTreeSet,
    io::Write,
    time::Instant,
};
use unicode_normalization::UnicodeNormalization;
#[cfg(test)]
use std::time::Duration;
pub(crate) const ROWS: usize = 50_000;
pub(crate) const PAGE: usize = 5_000;
pub(crate) const SCAN_MILLIS: u64 = 60_000;
pub(crate) const SQLITE_INSTRUCTIONS: u64 = 300_000_000;
pub(crate) const WORK_BYTES: usize = 128 * 1024 * 1024;
pub(crate) const FILE_BYTES: usize = 32 * 1024 * 1024;
const TYPE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const GUIDANCE: &str = "For deck-wide work use search_notes (named fields and up to 5000 compact notes), search_cards (expressions and up to 1000 compact cards), audit_cards, or download_notes (JSONL/CSV). Call get_capabilities for current tools and limits. If options or tools are absent from your client, refresh its Meguri tool list or reconnect, then list tools again.";
fn text_schema(max: usize) -> Value {
    json!({
        "type": "string", "minLength": 1, "maxLength": max
    })
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object", "additionalProperties": false, "properties": properties, "required": required
    })
}

fn rendered_side_schema() -> Value {
    json!({"type": "string", "enum": ["front", "back", "answer_only"]})
}

fn selector() -> Value {
    let mut schema = super::super::card_search::selector_schema();
    schema["required"] = json!([]);
    let p = &mut schema["properties"];
    p["deck_id"] = read_registry::id();
    p["include_descendants"] = json!({
        "type": "boolean", "default": true
    });
    p["note_type_id"] = read_registry::id();
    p["template_name"] = text_schema(1024);
    p["note_id_after"] = read_registry::id();
    p["note_id_before"] = read_registry::id();
    p["field_regex"] = json!({
        "type": "array", "maxItems": 16, "items": object(json!({
            "field": text_schema(1024), "pattern": text_schema(4096)
        }), &["field", "pattern"])
    });
    p["field_comparisons"] = json!({
        "type": "array", "maxItems": 16, "items": object(json!({
            "left": text_schema(1024), "operator": {
                "type": "string", "enum": ["contains", "equals"]
            }, "right": text_schema(1024)
        }), &["left", "operator", "right"])
    });
    schema
}

fn projection(schema: &mut Value) {
    schema["properties"]["fields"] = json!({
        "type": "array", "maxItems": 32, "uniqueItems": true, "items": text_schema(1024), "description": "Named fields only; omitted/empty returns identities only. Missing projected fields are null."
    });
    schema["properties"]["include_html"] = json!({
        "type": "boolean", "default": false, "description": "Return stored field HTML instead of HTML-free, whitespace-collapsed text. Text case is preserved in either form; HTML is never executed."
    });
}

pub(crate) fn download_schema() -> Value {
    let mut schema = note_schema();
    let properties = schema["properties"].as_object_mut().expect("note properties");
    for key in ["note_id", "limit", "cursor", "output"] {
        properties.remove(key);
    }
    schema["properties"]["format"] = json!({
        "type": "string", "enum": ["jsonl", "csv"]
    });
    schema["required"] = json!(["format", "fields"]);
    schema
}

pub(crate) fn compact_notes(args: &Value) -> bool {
    ["output", "search", "numeric_fields", "fields", "include_html", "include_descendants", "template_name", "note_id_after", "note_id_before", "field_regex", "field_comparisons"].iter().any(|key| args.get(key).is_some())|| args["limit"].as_u64().is_some_and(|limit| limit > 50)
}

pub(crate) fn note_schema() -> Value {
    let mut notes = crate::mcp_transport::descriptors::simple_note_schema();
    let extra = selector();
    notes["properties"].as_object_mut().expect("note properties").extend(extra["properties"].as_object().expect("selector properties").clone());
    projection(&mut notes);
    notes["properties"]["output"] = json!({
        "type": "string", "enum": ["table", "csv", "jsonl"],
        "description": "Omit for existing note objects. table returns columns (note_id, note_type_id, then fields.<name> for requested fields) and positional rows; missing fields are null. csv/jsonl require explicit fields and return projected file text in data, row_count and format, with exact matching_count, collection_revision and next_cursor. CSV has a formula-safe header on the first page only; concatenate data across pages for the complete file. Continue with identical filters, fields, include_html, output and limit."
    });
    notes["properties"]["search"]["description"] = json!("Native card search expression; matching siblings produce one note. ANDed with all other filters; fields only controls projection.");
    notes["properties"]["field_regex"]["description"] = json!("AND named-field regexes on HTML-free, collapsed NFC/case-folded text. Missing or empty values do not match.");
    notes["properties"]["field_comparisons"]["description"] = json!("AND left contains/equals right on normalized text; missing or empty operands do not match.");
    notes["properties"]["limit"] = json!({
        "type": "integer", "minimum": 1, "maximum": PAGE, "default": 20, "description": "Simple pages default to 20; compact projections default to 5000. Limits above 50 select compact identities/fields."
    });
    notes["properties"]["cursor"] = json!({
        "type": "string", "maxLength": 4096
    });
    notes
}

pub(crate) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let notes = note_schema();
    let audit = audit_schema::schema();
    vec![("search_notes", "Search distinct notes. note_id alone returns the full note with edit revision. query is a literal case-insensitive substring in stored fields; tag is exact. added_since/before and edited_since/before are RFC 3339 bounds (since inclusive, before exclusive); order oldest_first/newest_first preserves browse order. Native search accepts expressions (AND/OR, negation, deck:, tag:, note:, nid:, cid:, is:, prop: and named field wildcards), numeric_fields, deck_id (descendants default true in compact searches), note_type_id, template_name, exclusive note_id_after/before, named field_regex and field_comparisons (left contains/equals right). All supplied filters are ANDed; fields only selects output columns and does not limit filtering. Field regex/comparison predicates compare HTML-free, collapsed NFC/case-folded text; missing/empty operands do not match. Any projection/expression/field predicate or limit above 50 selects compact identities and requested fields only; omitted/empty fields returns identities only. Projected text preserves case, strips markup and collapses whitespace; include_html returns stored HTML. Compact pages default/max 5000, exact matching_count, revision-bound next_cursor; continue with identical arguments. Simple pages default 20/max 50, full fields/tags/revisions and added_at/edited_at when representable. Simple filters are optional and ANDed; use RFC 3339 such as 2026-12-14T00:00:00+01:00, compute yesterday in the user's own time zone; since is inclusive and before exclusive. When scan_incomplete is true, more matches may remain even when notes is empty. Continue next_cursor with the same filters, order and limit. Compact work caps: 50000 candidates, 128 MiB working set (per-row input/expansion plus retained caches; cumulative input may exceed it), 16 MiB type cache, 60 seconds/300M instructions; overflow fails without partial totals.", notes), ("audit_cards", audit_schema::DESCRIPTION, audit), ]
}
/// HTML-free inert comparison text. Block boundaries are spaces; media filenames,
/// script/style bodies and audio directives are not visible answers.
pub(super) fn normalized(text: &str) -> String {
    notes::simple_fold(&plain_text(text)).expect("Unicode simple fold tables")
}

fn plain_text(text: &str) -> String {
    browse::visible_text(text).nfc().collect()
}

fn regex(pattern: &str, literal: bool) -> Result<regex::Regex> {
    let expression = if literal {
        let text = normalized(pattern);
        if text.is_empty() {
            return Err(invalid());
        }
        regex::escape(&text)
    } else {
        pattern.nfc().collect()
    };
    regex::RegexBuilder::new(&expression).case_insensitive(true).dot_matches_new_line(true).size_limit(256 * 1024).dfa_size_limit(256 * 1024).build().map_err(|_| invalid())
}

struct Filters {
    regex: Vec<(String, regex::Regex)>,
    comparisons: Vec<(String, String, String)>,
}

pub(crate) fn audit_checks(args: &Value) -> Vec<&str> {
    args["checks"].as_array().map(|checks| checks.iter().filter_map(Value::as_str).collect())
        .unwrap_or_else(|| if ["rendered_queries", "rendered_comparisons", "rendered_lengths"].iter()
            .all(|key| args[key].as_array().is_none_or(Vec::is_empty)) {
            vec!["answer_visible_on_front"]
        } else {
            vec![]
        })
}

impl Filters {
    fn new(args: &Value) -> Result<Self> {
        let mut out = Self {
            regex: vec![], comparisons: vec![]
        };
        if let Some(filters) = args["field_regex"].as_array() {
            for f in filters {
                out.regex.push((f["field"].as_str().ok_or_else(invalid)?.into(), regex(f["pattern"].as_str().ok_or_else(invalid)?, false)?));
            }
        }
        if let Some(filters) = args["field_comparisons"].as_array() {
            for f in filters {
                out.comparisons.push((f["left"].as_str().ok_or_else(invalid)?.into(), f["operator"].as_str().ok_or_else(invalid)?.into(), f["right"].as_str().ok_or_else(invalid)?.into()));
            }
        }
        Ok(out)
    }
    fn names(&self) -> std::collections::BTreeSet<String> {
        self.regex.iter().map(|(name, _)| name.clone())
            .chain(self.comparisons.iter().flat_map(|(left, _, right)| [left.clone(), right.clone()]))
            .collect()
    }

    fn note_matches(&self, note: &read::StoredNote, nt: &Notetype) -> Result<bool> {
        if self.regex.is_empty() && self.comparisons.is_empty() {
            return Ok(true);
        }
        Ok(self.matches(&fields(note, nt, &self.names())?))
    }

    fn matches(&self, fields: &BTreeMap<String, String>) -> bool {
        self.regex.iter().all(|(name, re)| fields.get(name.as_str()).is_some_and(|s| !s.is_empty() && re.is_match(s))) && self.comparisons.iter().all(|(left, op, right)| {
            fields.get(left.as_str()).zip(fields.get(right.as_str())).is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && if op == "contains" {
                a.contains(b)
            } else {
                a == b
            })
        })
    }
}

// Reserve scratch before loading each row. This covers the 16 MiB DOM ceiling,
// renderer's 1 MiB allocation/work cap, field splitting/normalization, predicate
// operands and output serialization. Retained IDs/caches are charged separately.
const ROW_SCRATCH: usize = 32 * 1024 * 1024;
fn filter_work(args: &Value) -> usize {
    let regexes = args["field_regex"].as_array().map_or(0, Vec::len)
        + args["rendered_queries"].as_array().map_or(0, |queries|queries.iter().filter(|q|q["regex"]==true).count());
    // Compiled regex plus lazy DFA and engine overhead, retained during rows.
    regexes * 2 * 1024 * 1024
}

struct Work {
    started: Instant,
    bytes: usize,
    row_bytes: usize,
    types: BTreeMap<i64, Notetype>,
    type_bytes: usize,
}

impl Work {
    fn new() -> Self {
        Self { started: limits::started(), bytes: 2 * 1024 * 1024,
            row_bytes: 0, types: BTreeMap::new(), type_bytes: 0 }
    }
    fn check(&self) -> Result<()> {
        limits::check_since(self.started)?;
        let actual = self.bytes.saturating_add(self.row_bytes);
        let limit=limits::working_limit();
        if actual > limit {
            return Err(Error::too_large(actual as u64, limit as u64, "working_set_bytes"));
        }
        Ok(())
    }
    // Only allocations that survive this row belong in the retained budget.
    fn charge(&mut self, n: usize) -> Result<()> {
        self.bytes = self.bytes.saturating_add(n);
        self.check()
    }
    fn load(&mut self, c: &Connection, id: i64) -> Result<read::StoredNote> {
        self.row_bytes = 0;
        self.check()?;
        let note_bytes = note_work(c, id, false)?;
        // Conservative allocation allowance: raw SQLite input, split vectors,
        // Unicode normalization, field maps and temporary predicate copies.
        self.row_bytes = ROW_SCRATCH.saturating_add(note_bytes.saturating_mul(64));
        self.check()?;
        let note = read::stored_note(c, id)?.ok_or_else(unsupported)?;
        if !self.types.contains_key(&note.mid) {
            let layout = note_work(c, id, true)?.saturating_sub(note_bytes);
            // Measure before decoding, including object/vector/tree overhead.
            self.charge(layout.saturating_mul(8).saturating_add(256))?;
            let nt = read::notetype(c, note.mid)?;
            let n = notetype_work(&nt);
            self.type_bytes = self.type_bytes.saturating_add(n);
            if self.type_bytes > TYPE_BYTES {
                return Err(Error::too_large(self.type_bytes as u64, TYPE_BYTES as u64, "working_set_bytes"));
            }
            self.types.insert(note.mid, nt);
        }
        self.check()?;
        Ok(note)
    }
}

fn fields(
    note: &read::StoredNote,
    nt: &Notetype,
    names: &std::collections::BTreeSet<String>,
) -> Result<BTreeMap<String, String>> {
    let values = note.fields.split('\u{1f}').collect::<Vec<_>>();
    if values.len() != nt.fields.len() {
        return Err(unsupported());
    }
    Ok(nt.fields.iter().zip(values)
        .filter(|(field, _)| names.contains(&field.name))
        .map(|(field, value)| (field.name.clone(), normalized(value)))
        .collect())
}

pub(in crate::collection::mcp) fn predicate(c: &Connection, args: &Value, timing: &super::super::history::Timing) -> Result<super::super::card_search::Predicate> {
    let mut search = args.clone();
    if search.get("search").is_none() {
        search["search"] = json!("");
    }
    let mut p = super::super::card_search::compile(c, &search, timing)?;
    for (key, col, op) in [("note_id_after", "n.id", ">"), ("note_id_before", "n.id", "<")] {
        if let Some(s) = args[key].as_str() {
            let b = p.bind(input::id(s)?);
            p.and(format!("{col}{op}{b}"));
        }
    }
    if let Some(s) = args["deck_id"].as_str() {
        let id = input::id(s)?;
        let name: Option<Option<String>> = c.query_row("SELECT CASE WHEN octet_length(name)<=4096 THEN name END FROM decks WHERE id=?1", [id], |r| r.get(0)).optional().map_err(sql_error)?;
        let name = name.ok_or_else(|| Error::new("not_found"))?.ok_or_else(too_large)?;
        let scope = if args["include_descendants"] == false {
            let b = p.bind(id);
            format!("SELECT {b}")
        } else {
            let expression = p.bind(format!("^{}(?:$|\u{1f})", regex::escape(&name)));
            format!("SELECT id FROM decks WHERE mg_pattern({},{expression})",super::super::card_search::bounded_column("name"))
        };
        p.and(format!("(c.did IN ({scope}) OR (c.odid!=0 AND c.odid IN ({scope})))"));
    }
    if let Some(name) = args["template_name"].as_str() {
        // Decode just the bounded kind using the same model codec as read::notetype.
        c.create_scalar_function("mg_bulk_cloze", 1, rusqlite::functions::FunctionFlags::SQLITE_UTF8 | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC | rusqlite::functions::FunctionFlags::SQLITE_DIRECTONLY, |ctx| {
            let bytes = match ctx.get_raw(0) {
                rusqlite::types::ValueRef::Blob(bytes) => bytes, _ => return Err(rusqlite::Error::InvalidQuery)
            };
            if bytes.len() > MAX_OBJECT_BYTES {
                return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_TOOBIG), None));
            }
            super::super::card_search::charge_input(bytes.len()).map_err(|_| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_TOOBIG), None))?;
            let config = meguri_model::proto::ProtoBlob::<meguri_model::proto::notetype::NotetypeConfig>::decode(bytes).map_err(|_| rusqlite::Error::InvalidQuery)?;
            Ok(config.kind == 1)
        }).map_err(sql_error)?;
        let b = p.bind(name.to_owned());
        let config=super::super::card_search::bounded_column("nt.config");
        p.and(format!("c.id IS NOT NULL AND EXISTS(SELECT 1 FROM templates t JOIN notetypes nt ON nt.id=t.ntid WHERE t.ntid=n.mid AND t.name={b} COLLATE unicase AND (t.ord=c.ord OR (t.ord=0 AND mg_bulk_cloze({config}))))"));
    }
    for (since, before, column, millis) in [("added_since", "added_before", "n.id", true), ("edited_since", "edited_before", "n.mod", false)] {
        let (lo, hi) = crate::mcp_dates::bounds(args[since].as_str(), args[before].as_str(), millis).ok_or_else(invalid)?;
        if let Some(lo) = lo {
            let b = p.bind(lo);
            p.and(format!("{column}>={b}"));
        }
        if let Some(hi) = hi {
            let b = p.bind(hi);
            p.and(format!("{column}<{b}"));
        }
    }
    Ok(p)
}

struct Observation {
    revision: String,
    shape: String,
    after: i64,
    now: i64,
}

fn observe(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value) -> Result<Observation> {
    let revision = super::super::management::expected_revision(backend, c, ctx)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let timing = super::super::history::Timing::read(c, now)?;
    let mut shape = args.clone();
    shape.as_object_mut().ok_or_else(invalid)?.remove("cursor");
    let shape = tokens::shape(&(shape, &revision, timing.inputs()))?;
    let page = backend.page(args["cursor"].as_str(), ctx, name, &shape)?;
    if page.as_ref().is_some_and(|p| p.kind != 0) {
        return Err(invalid());
    }
    let (observed, after) = page.map_or((now, 0), |p|(p.after / 65536, p.after % 65536));
    if observed < now - 600 || observed > now + 1 {
        return Err(conflict());
    }
    Ok(Observation {
        revision, shape, after, now: observed
    })
}

fn ids(c: &Connection, p: &super::super::card_search::Predicate, notes: bool) -> Result<Vec<i64>> {
    let sql = if notes {
        format!("SELECT DISTINCT n.id FROM notes n LEFT JOIN cards c ON c.nid=n.id WHERE ({}) AND n.id>0 ORDER BY n.id LIMIT {}", p.sql, ROWS + 1)
    } else {
        format!("SELECT c.id {} WHERE ({}) AND c.id>0 ORDER BY c.id LIMIT {}", super::super::card_search::FROM, p.sql, ROWS + 1)
    };
    let mut q = c.prepare(&sql).map_err(sql_error)?;
    let ids = q.query_map(rusqlite::params_from_iter(&p.values), |r| r.get(0)).map_err(sql_error)?.collect::<rusqlite::Result<Vec<i64>>>().map_err(sql_error)?;
    if ids.len() > ROWS {
        return Err(Error::too_large(ids.len() as u64, ROWS as u64, "candidates"));
    }
    Ok(ids)
}

pub(crate) fn search(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _clock = ScanClock::new();
    let mut result = output::search(backend, c, ctx, args)?;
    super::super::card_search::attach_deck_warnings(c, args, &mut result)?;
    Ok(result)
}

/// The export adapter supplies a pinned read transaction off publication, plus
/// capacity and disk reservations. No SQLite snapshot or full-file fallback.
impl Backend {
    pub(crate) fn projected_download(&self, c: &Connection, ctx: &Context, args: &Value, writer: &mut impl Write) -> Result<(usize, String)> {
        output::download(self, c, ctx, args, writer)
    }
}

fn result_size_error(actual: usize, limit: usize) -> Error {
    Error::too_large(actual as u64, limit as u64, "result_bytes")
}

fn write_file(writer: &mut impl Write, line: &str, bytes: &mut usize) -> Result<()> {
    *bytes = bytes.checked_add(line.len()).ok_or_else(too_large)?;
    if *bytes > FILE_BYTES {
        return Err(Error::too_large( *bytes as u64, FILE_BYTES as u64, "result_bytes"));
    }
    writer.write_all(line.as_bytes())?;
    Ok(())
}

fn csv_row(values: &[String]) -> String {
    let cells = values.iter().map(|value| {
        // Also protect formulas hidden after leading whitespace/control bytes.
        let formula = value.trim_start_matches(| c: char | c.is_whitespace()|| c.is_control()).starts_with(['=', '+', '-', '@'])|| value.starts_with(['\t', '\r', '\n']);
        format!("\"{}{}\"", if formula {
            "'"
        } else {
            ""
        }, value.replace('"', "\"\""))
    }).collect::<Vec<_>>();
    format!("{}\r\n", cells.join(","))
}

pub(crate) fn validate_note_arguments(args: &Value) -> Result<()> {
    if matches!(args["output"].as_str(), Some("csv" | "jsonl")) && !args["fields"].is_array() {
        return Err(invalid());
    }
    if args.get("note_id").is_some() && args.as_object().is_none_or(|object| object.len() != 1) {
        return Err(invalid());
    }
    for (since, before, millis) in [("added_since", "added_before", true), ("edited_since", "edited_before", false)] {
        crate::mcp_dates::bounds(args[since].as_str(), args[before].as_str(), millis).ok_or_else(invalid)?;
    }
    Filters::new(args)?;
    Ok(())
}

impl Backend {
    pub(crate) fn validate_projected_download(&self, c: &Connection, args: &Value) -> Result<()> {
        validate_download(args)?;
        let _scope = super::super::card_search::SearchScope::streaming();
        let timing = super::super::history::Timing::read(c, time::OffsetDateTime::now_utc().unix_timestamp())?;
        predicate(c, args, &timing)?;
        Ok(())
    }
}

pub(crate) fn validate_download(args: &Value) -> Result<()> {
    if !args.is_object() || size(args)? > MAX_REQUEST_BYTES { return Err(invalid()); }
    read_registry::validate(&download_schema(), args)?;
    if args.get("include_descendants").is_some() && args.get("deck_id").is_none() {
        return Err(invalid());
    }
    if args.get("note_id_after").zip(args.get("note_id_before")).is_some_and(|(a, b)| a.as_str().and_then(|s| s.parse::<i64>().ok()) >= b.as_str().and_then(|s| s.parse::<i64>().ok())) {
        return Err(invalid());
    }
    validate_note_arguments(args)?;
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod audit_tests;

#[cfg(test)]
#[path = "deck_warning_tests.rs"]
mod deck_warning_tests;
