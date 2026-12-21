// SPDX-License-Identifier: MIT
//! Native, read-only bulk projections and inert card audits. Write selectors
//! deliberately do not accept these additional field predicates.
use super::*;
use meguri_model::notetype::Notetype;
use std::{
    io::Write,
    time::{Duration, Instant},
};
use unicode_normalization::UnicodeNormalization;
pub(crate) const ROWS: usize = 50_000;
pub(crate) const PAGE: usize = 5_000;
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
    for key in ["note_id", "limit", "cursor"] {
        properties.remove(key);
    }
    schema["properties"]["format"] = json!({
        "type": "string", "enum": ["jsonl", "csv"]
    });
    schema["required"] = json!(["format", "fields"]);
    schema
}

pub(crate) fn compact_notes(args: &Value) -> bool {
    ["search", "numeric_fields", "fields", "include_html", "include_descendants", "template_name", "note_id_after", "note_id_before", "field_regex", "field_comparisons"].iter().any(|key| args.get(key).is_some())|| args["limit"].as_u64().is_some_and(|limit| limit > 50)
}

pub(crate) fn note_schema() -> Value {
    let mut notes = crate::mcp_transport::descriptors::simple_note_schema();
    let extra = selector();
    notes["properties"].as_object_mut().expect("note properties").extend(extra["properties"].as_object().expect("selector properties").clone());
    projection(&mut notes);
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
    let mut audit = selector();
    audit["properties"]["checks"] = json!({
        "type": "array", "minItems": 1, "maxItems": 4, "uniqueItems": true, "items": {
            "type": "string", "enum": ["answer_visible_on_front", "empty_front", "empty_back", "missing_fields"]
        }
    });
    audit["properties"]["answer_field"] = text_schema(1024);
    audit["properties"]["missing_fields"] = json!({
        "type": "array", "minItems": 1, "maxItems": 32, "uniqueItems": true, "items": text_schema(1024)
    });
    audit["properties"]["rendered_queries"] = json!({
        "type": "array", "maxItems": 16, "items": object(json!({
            "side": rendered_side_schema(), "pattern": text_schema(4096), "regex": {
                "type": "boolean", "default": false
            }
        }), &["side", "pattern"])
    });
    audit["properties"]["rendered_comparisons"] = json!({
        "type": "array", "maxItems": 16, "items": object(json!({
            "left": rendered_side_schema(), "operator": {
                "type": "string", "enum": ["contains", "equals", "starts_with", "ends_with"]
            }, "right": rendered_side_schema(), "negate": {
                "type": "boolean", "default": false
            }
        }), &["left", "operator", "right"]),
        "description": "AND strict normalized side comparisons; both operands must be nonempty, even with negate. back includes FrontSide; answer_only omits its echo. No answer inference."
    });
    audit["properties"]["rendered_lengths"] = json!({
        "type": "array", "maxItems": 16, "items": object(json!({
            "side": rendered_side_schema(), "operator": {
                "type": "string", "enum": ["=", "!=", "<", "<=", ">", ">="]
            }, "value": {"type": "integer", "minimum": 0, "maximum": 1000000}
        }), &["side", "operator", "value"]),
        "description": "AND lengths of normalized side text in Unicode scalar values; empty text has length zero."
    });
    audit["properties"]["limit"] = json!({
        "type": "integer", "minimum": 1, "maximum": PAGE, "default": PAGE
    });
    audit["properties"]["cursor"] = text_schema(2048);
    vec![("search_notes", "Search distinct notes. note_id alone returns the full note with edit revision. query is a literal case-insensitive substring in stored fields; tag is exact. added_since/before and edited_since/before are RFC 3339 bounds (since inclusive, before exclusive); order oldest_first/newest_first preserves browse order. Native search accepts expressions (AND/OR, negation, deck:, tag:, note:, nid:, cid:, is:, prop: and named field wildcards), numeric_fields, deck_id (descendants default true in compact searches), note_type_id, template_name, exclusive note_id_after/before, named field_regex and field_comparisons (left contains/equals right). All supplied filters are ANDed; fields only selects output columns and does not limit filtering. Field regex/comparison predicates compare HTML-free, collapsed NFC/case-folded text; missing/empty operands do not match. Any projection/expression/field predicate or limit above 50 selects compact identities and requested fields only; omitted/empty fields returns identities only. Projected text preserves case, strips markup and collapses whitespace; include_html returns stored HTML. Compact pages default/max 5000, exact matching_count, revision-bound next_cursor; continue with identical arguments. Simple pages default 20/max 50, full fields/tags/revisions and added_at/edited_at when representable. Simple filters are optional and ANDed; use RFC 3339 such as 2026-12-14T00:00:00+01:00, compute yesterday in the user's own time zone; since is inclusive and before exclusive. When scan_incomplete is true, more matches may remain even when notes is empty. Continue next_cursor with the same filters, order and limit. Compact work caps: 50000 candidates, 128 MiB input, 16 MiB type cache, 12 seconds/300M instructions; overflow fails without partial totals.", notes), ("audit_cards", "Native read-only bulk audit by advanced search, deck scope (descendants default true), note type and template name. AND all rendered_queries (literal or regex), rendered_comparisons and rendered_lengths on HTML-free, whitespace-collapsed NFC/case-folded front/back/answer_only text. back includes FrontSide; answer_only omits its echo. Comparisons are strict with no heuristics; both operands must be nonempty even when negated. Lengths count Unicode scalar values, including zero. Optional checks are ORed, then ANDed with all rendered predicates. Checks: answer_visible_on_front, empty_front, empty_back (excluding FrontSide echo), missing_fields (absent or normalized empty named fields). Default check answer_visible_on_front only when checks are omitted and all three rendered predicate arrays are omitted/empty. answer_field requires that check and explicitly selects the answer; otherwise infer answer-only rendered text with FrontSide echo removed. For explanations, also consider directly referenced answer-side field fragments absent from the question (at least 3 characters); use answer_field for shorter fragments. Uses inert preview expansion per card, no script/media execution or five-preview cap. Reports exact examined/matched/skipped/unreliable counts, reason counts, up to 5 short examples and paged matching_card_ids. Unsupported/visual/dynamic rendering is disclosed as unreliable and excluded; static text cannot determine browser visibility. Media is not played; media-only sides have zero normalized text length for rendered filters but do not match empty_front/empty_back. At most 50000 cards, 128 MiB work, 12 seconds/300M instructions; overflow rejects, never partial totals. Default/max page 5000 IDs; cursor binds revision and frozen time.", audit), ]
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

// Side indices are validated once, before visiting any cards.
fn rendered_side(value: &Value) -> Result<usize> {
    match value.as_str() {
        Some("front") => Ok(0),
        Some("back") => Ok(1),
        Some("answer_only") => Ok(2),
        _ => Err(invalid()),
    }
}

#[derive(Clone, Copy)]
enum RenderedComparisonOp {
    Contains,
    Equals,
    StartsWith,
    EndsWith,
}

#[derive(Clone, Copy)]
enum RenderedLengthOp {
    Equal,
    NotEqual,
    LessThan,
    LessOrEqual,
    GreaterThan,
    GreaterOrEqual,
}

struct RenderedFilters {
    queries: Vec<(usize, regex::Regex)>,
    comparisons: Vec<(usize, RenderedComparisonOp, usize, bool)>,
    lengths: Vec<(usize, RenderedLengthOp, usize)>,
}

impl RenderedFilters {
    fn new(args: &Value) -> Result<Self> {
        let mut out = Self { queries: vec![], comparisons: vec![], lengths: vec![] };
        if let Some(queries) = args["rendered_queries"].as_array() {
            for q in queries {
                out.queries.push((rendered_side(&q["side"])?, regex(q["pattern"].as_str().ok_or_else(invalid)?, q["regex"] != true)?));
            }
        }
        if let Some(comparisons) = args["rendered_comparisons"].as_array() {
            for comparison in comparisons {
                let op = match comparison["operator"].as_str() {
                    Some("contains") => RenderedComparisonOp::Contains,
                    Some("equals") => RenderedComparisonOp::Equals,
                    Some("starts_with") => RenderedComparisonOp::StartsWith,
                    Some("ends_with") => RenderedComparisonOp::EndsWith,
                    _ => return Err(invalid()),
                };
                let negate = comparison.get("negate").map(|v| v.as_bool().ok_or_else(invalid)).transpose()?.unwrap_or(false);
                out.comparisons.push((rendered_side(&comparison["left"])?, op, rendered_side(&comparison["right"])?, negate));
            }
        }
        if let Some(lengths) = args["rendered_lengths"].as_array() {
            for length in lengths {
                let op = match length["operator"].as_str() {
                    Some("=") => RenderedLengthOp::Equal,
                    Some("!=") => RenderedLengthOp::NotEqual,
                    Some("<") => RenderedLengthOp::LessThan,
                    Some("<=") => RenderedLengthOp::LessOrEqual,
                    Some(">") => RenderedLengthOp::GreaterThan,
                    Some(">=") => RenderedLengthOp::GreaterOrEqual,
                    _ => return Err(invalid()),
                };
                let value = length["value"].as_u64().filter(|n| *n <= 1_000_000).ok_or_else(invalid)?;
                out.lengths.push((rendered_side(&length["side"])?, op, usize::try_from(value).map_err(|_| invalid())?));
            }
        }
        Ok(out)
    }

    fn matches(&self, sides: [&str; 3]) -> bool {
        if !self.queries.iter().all(|(side, re)| !sides[*side].is_empty() && re.is_match(sides[*side])) {
            return false;
        }
        if !self.comparisons.iter().all(|(left, op, right, negate)| {
            let (left, right) = (sides[*left], sides[*right]);
            !left.is_empty() && !right.is_empty() && (*negate != match *op {
                RenderedComparisonOp::Contains => left.contains(right),
                RenderedComparisonOp::Equals => left == right,
                RenderedComparisonOp::StartsWith => left.starts_with(right),
                RenderedComparisonOp::EndsWith => left.ends_with(right),
            })
        }) {
            return false;
        }
        let mut lengths = [None; 3];
        self.lengths.iter().all(|(side, op, value)| {
            let length = *lengths[*side].get_or_insert_with(|| sides[*side].chars().count());
            match *op {
                RenderedLengthOp::Equal => length == *value,
                RenderedLengthOp::NotEqual => length != *value,
                RenderedLengthOp::LessThan => length < *value,
                RenderedLengthOp::LessOrEqual => length <= *value,
                RenderedLengthOp::GreaterThan => length > *value,
                RenderedLengthOp::GreaterOrEqual => length >= *value,
            }
        })
    }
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

struct Work {
    started: Instant,
    bytes: usize,
    types: BTreeMap<i64, Notetype>,
    type_bytes: usize,
}

impl Work {
    fn new() -> Self {
        Self {
            started: Instant::now(), bytes: 0, types: BTreeMap::new(), type_bytes: 0
        }
    }
    fn charge(&mut self, n: usize) -> Result<()> {
        super::super::card_search::charge_input(n)?;
        self.bytes = self.bytes.checked_add(n).ok_or_else(too_large)?;
        if self.bytes > WORK_BYTES {
            return Err(Error::too_large(self.bytes as u64, WORK_BYTES as u64, "bytes"));
        }
        if self.started.elapsed() >= Duration::from_secs(12) {
            return Err(too_large());
        }
        Ok(())
    }
    fn load(&mut self, c: &Connection, id: i64) -> Result<read::StoredNote> {
        let note_bytes = note_work(c, id, false)?;
        self.charge(note_bytes)?;
        let note = read::stored_note(c, id)?.ok_or_else(unsupported)?;
        if !self.types.contains_key(&note.mid) {
            self.charge(note_work(c, id, true)?.saturating_sub(note_bytes))?;
            let nt = read::notetype(c, note.mid)?;
            let n = notetype_work(&nt);
            self.type_bytes += n;
            if self.type_bytes > TYPE_BYTES {
                return Err(too_large());
            }
            self.types.insert(note.mid, nt);
        }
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
            format!("SELECT id FROM decks WHERE mg_pattern(name,{expression})")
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
        p.and(format!("c.id IS NOT NULL AND EXISTS(SELECT 1 FROM templates t JOIN notetypes nt ON nt.id=t.ntid WHERE t.ntid=n.mid AND t.name={b} COLLATE unicase AND (t.ord=c.ord OR (t.ord=0 AND mg_bulk_cloze(nt.config))))"));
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

fn projected(note: &read::StoredNote, nt: &Notetype, args: &Value) -> Result<Value> {
    let raw = note.fields.split('\u{1f}').collect::<Vec<_>>();
    if raw.len() != nt.fields.len() {
        return Err(unsupported());
    }
    let mut fields = serde_json::Map::new();
    if let Some(names) = args["fields"].as_array() {
        for name in names {
            let name = name.as_str().ok_or_else(invalid)?;
            let value = nt.fields.iter().position(|f| f.name == name).map(|i| if args["include_html"] == true {
                raw[i].to_owned()
            } else {
                plain_text(raw[i])
            });
            fields.insert(name.into(), json!(value));
        }
    }
    let value = json!({
        "note_id": note.id.to_string(), "note_type_id": note.mid.to_string(), "fields": fields
    });
    checked_record(&value)?;
    Ok(value)
}

fn paged(backend: &Backend, ctx: &Context, name: &str, observation: &Observation, total: usize, items: Vec<Value>, more: bool, key: &str) -> Result<Value> {
    let next = observation.after + items.len() as i64;
    let mut result = json!({
        "matching_count": total, "collection_revision": observation.revision, "next_cursor": if more {
            Some(backend.page_token(ctx, name, &observation.shape, 0, observation.now * 65536 + next)?)
        } else {
            None
        }
    });
    result[key] = json!(items);
    Ok(result)
}

pub(super) fn search(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _scope = super::super::card_search::SearchScope::new(true);
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "search_notes", args)?;
    let timing = super::super::history::Timing::read(c, observation.now)?;
    let filters = Filters::new(args)?;
    let p = predicate(c, args, &timing)?;
    let mut candidates = ids(c, &p, true)?;
    work.charge(candidates.len() * 8)?;
    if args["order"] == "newest_first" {
        candidates.reverse();
    }
    let mut total = 0;
    let mut out = vec![];
    let mut bytes = 0;
    let mut more = false;
    let limit = args["limit"].as_u64().unwrap_or(PAGE as u64) as usize;
    for id in candidates {
        let note = work.load(c, id)?;
        let nt = &work.types[&note.mid];
        if !filters.note_matches(&note, nt)? {
            continue;
        }
        let offset = total;
        total += 1;
        if offset < observation.after as usize {
            continue;
        }
        if out.len() == limit || more {
            more = true;
            continue;
        }
        let value = projected(&note, nt, args)?;
        let n = size(&value)? + 1;
        if bytes + n + TOKEN_RESERVE + 4096 > MAX_RESULT_BYTES {
            if out.is_empty() {
                return Err(too_large());
            }
            more = true;
            continue;
        }
        bytes += n;
        out.push(value);
    }
    if observation.after as usize > total {
        return Err(invalid());
    }
    paged(backend, ctx, "search_notes", &observation, total, out, more, "notes")
}
/// The export adapter supplies a pinned read transaction off publication, plus
/// capacity and disk reservations. No SQLite snapshot or full-file fallback.
impl Backend {
    pub(crate) fn projected_download(&self, c: &Connection, ctx: &Context, args: &Value, writer: &mut impl Write) -> Result<(usize, String)> {
        let _scope = super::super::card_search::SearchScope::new(true);
        let mut work = Work::new();
        let observation = observe(self, c, ctx, "download_notes", args)?;
        let timing = super::super::history::Timing::read(c, observation.now)?;
        let filters = Filters::new(args)?;
        let p = predicate(c, args, &timing)?;
        let mut candidates = ids(c, &p, true)?;
        work.charge(candidates.len() * 8)?;
        if args["order"] == "newest_first" {
            candidates.reverse();
        }
        let mut bytes = 0;
        let mut count = 0;
        if args["format"] == "csv" {
            let mut columns = vec!["note_id".to_owned(), "note_type_id".to_owned()];
            columns.extend(args["fields"].as_array().ok_or_else(invalid)?.iter().map(|v| v.as_str().map(str::to_owned).ok_or_else(invalid)).collect::<Result<Vec<_>>>()?);
            write_file(writer, &csv_row(&columns), &mut bytes)?;
        }
        for id in candidates {
            let note = work.load(c, id)?;
            let nt = &work.types[&note.mid];
            if !filters.note_matches(&note, nt)? {
                continue;
            }
            let row = projected(&note, nt, args)?;
            let line = if args["format"] == "csv" {
                let mut columns = vec![note.id.to_string(), note.mid.to_string()];
                columns.extend(args["fields"].as_array().ok_or_else(invalid)?.iter().map(|name| Ok(row["fields"][name.as_str().ok_or_else(invalid)?].as_str().unwrap_or("").to_owned())).collect::<Result<Vec<_>>>()?);
                csv_row(&columns)
            } else {
                let mut s = serde_json::to_string(&row).map_err(|_| unsupported())?;
                s.push('\n');
                s
            };
            write_file(writer, &line, &mut bytes)?;
            count += 1;
        }
        Ok((count, observation.revision))
    }
}

fn write_file(writer: &mut impl Write, line: &str, bytes: &mut usize) -> Result<()> {
    *bytes = bytes.checked_add(line.len()).ok_or_else(too_large)?;
    if *bytes > FILE_BYTES {
        return Err(Error::too_large( *bytes as u64, FILE_BYTES as u64, "bytes"));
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

pub(super) fn audit(backend: &Backend, c: &Connection, ctx: &Context, args: &Value) -> Result<Value> {
    let _scope = super::super::card_search::SearchScope::new(true);
    let mut work = Work::new();
    let observation = observe(backend, c, ctx, "audit_cards", args)?;
    let timing = super::super::history::Timing::read(c, observation.now)?;
    let filters = Filters::new(args)?;
    let rendered_filters = RenderedFilters::new(args)?;
    let checks = audit_checks(args);
    let p = predicate(c, args, &timing)?;
    let candidates = ids(c, &p, false)?;
    work.charge(candidates.len() * 8)?;
    let mut examined = 0;
    let mut matched = 0;
    let mut skipped = 0;
    let mut unreliable = 0;
    let mut reasons = BTreeMap::<String, usize>::new();
    let mut examples = vec![];
    let mut matches = vec![];
    let limit = args["limit"].as_u64().unwrap_or(PAGE as u64) as usize;
    for id in candidates {
        work.charge(64)?;
        let (nid, ordinal, deck_id, flag): (i64, i64, i64, i64) = c.query_row("SELECT nid,ord,CASE WHEN odid!=0 THEN odid ELSE did END,flags&7 FROM cards WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql_error)?;
        let note = match work.load(c, nid) {
            Ok(note) => note, Err(error) if matches!(error.code, "unsupported_collection" | "not_found") => {
                examined += 1;
                skipped += 1;
                *reasons.entry("invalid_note_or_type".into()).or_default() += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        let nt = &work.types[&note.mid];
        let mut names = filters.names();
        if let Some(name) = args["answer_field"].as_str() {
            names.insert(name.to_owned());
        }
        if checks.contains(&"missing_fields") {
            if let Some(missing) = args["missing_fields"].as_array() {
                names.extend(missing.iter().filter_map(Value::as_str).map(str::to_owned));
            } else {
                names.extend(nt.fields.iter().map(|field| field.name.clone()));
            }
        }
        let mut normalized_fields = match fields(&note, nt, &names) {
            Ok(fields) => fields,
            Err(_) => {
                examined += 1;
                skipped += 1;
                *reasons.entry("field_layout_mismatch".into()).or_default() += 1;
                continue;
            }
        };
        if !filters.matches(&normalized_fields) {
            continue;
        }
        examined += 1;
        let ordinal = match u16::try_from(ordinal) {
            Ok(ordinal) => ordinal, Err(_) => {
                skipped += 1;
                *reasons.entry("invalid_template_ordinal".into()).or_default() += 1;
                continue;
            }
        };
        let deck: Option<Option<String>> = c.query_row("SELECT CASE WHEN octet_length(name)<=4096 THEN name END FROM decks WHERE id=?1", [deck_id], |r| r.get(0)).optional().map_err(sql_error)?;
        let deck = match deck {
            Some(Some(name)) => meguri_model::deck::human_name(&name), _ => {
                skipped += 1;
                *reasons.entry("missing_or_oversized_deck".into()).or_default() += 1;
                continue;
            }
        };
        let rendered = previews::audit(nt, &note.fields, &note.tags, ordinal, &deck, flag, id);
        let (preview, answer_only, charged, answer_fields) = match rendered {
            Ok(v) => v, Err(()) => {
                work.charge(previews::MAX_WORK)?;
                skipped += 1;
                *reasons.entry("renderer_limit_or_unsupported_layout".into()).or_default() += 1;
                continue;
            }
        };
        // Catch CPU and allocation work that happened outside SQLite's hook.
        work.charge(charged)?;
        let nt = &work.types[&note.mid];
        if checks.contains(&"answer_visible_on_front") && args["answer_field"].is_null() {
            let names = answer_fields.iter().cloned().collect();
            normalized_fields.extend(fields(&note, nt, &names)?);
        }
        let mut uncertain = vec![];
        if let Some(warnings) = preview["warnings"].as_array() {
            for warning in warnings.iter().filter_map(Value::as_str) {
                if !matches!(warning, "untrusted_html_css_requires_sandbox" | "audio_not_played") {
                    uncertain.push(warning.to_owned());
                }
            }
        }
        // Inspect only expanded dependencies and collection CSS. Unused fields
        // and template branches cannot make a rendered card unreliable.
        let front_html = preview["front"].as_str().ok_or_else(unsupported)?;
        let back_html = preview["back"].as_str().ok_or_else(unsupported)?;
        let mut visual = nt.config.css.clone();
        visual.push_str(front_html);
        visual.push_str(back_html);
        work.charge(visual.len())?;
        static VISIBILITY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)display\s*:\s*none|visibility\s*:\s*(?:hidden|collapse)|opacity\s*:\s*(?:0(?:\.0*)?|\.0+)(?:[^.0-9]|$)|<script\b|<iframe\b|<object\b|<[a-z][^>]*\shidden(?:\s|=|>)").expect("inert visibility markers"));
        if VISIBILITY.is_match(&visual) {
            uncertain.push("dynamic_or_visual_visibility".into());
        }
        let media = |html: &str| {
            static MEDIA: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)<(?:img|audio|video|svg|canvas)\b|\[sound:").expect("media markers"));
            MEDIA.is_match(html)
        };
        let front_media = media(front_html);
        let answer_media = media(&answer_only);
        if !uncertain.is_empty() {
            unreliable += 1;
            for reason in uncertain {
                *reasons.entry(reason).or_default() += 1;
            }
            continue;
        }
        let front = normalized(preview["front"].as_str().ok_or_else(unsupported)?);
        let back = normalized(preview["back"].as_str().ok_or_else(unsupported)?);
        let answer_only = normalized(&answer_only);
        let answer_missing = checks.contains(&"answer_visible_on_front") && args["answer_field"].as_str().map_or(answer_only.is_empty(), |name| normalized_fields.get(name).is_none_or(String::is_empty));
        if !rendered_filters.matches([&front, &back, &answer_only]) {
            continue;
        }
        let mut issues = vec![];
        for check in &checks {
            match *check {
                "empty_front" if front.is_empty() && !front_media => issues.push("empty_front"),
                "empty_back" if answer_only.is_empty() && !answer_media => issues.push("empty_back"),
                "missing_fields" => {
                    let missing = if let Some(names) = args["missing_fields"].as_array() {
                        names.iter().any(|name| name.as_str().is_none_or(|name| normalized_fields.get(name).is_none_or(String::is_empty)))
                    } else {
                        normalized_fields.values().any(String::is_empty)
                    };
                    if missing {
                        issues.push("missing_fields");
                    }
                }
                "answer_visible_on_front" if !answer_missing => {
                    let explicit = args["answer_field"].as_str();
                    let needle = explicit.and_then(|name| normalized_fields.get(name));
                    if explicit.is_some() && needle.is_none_or(String::is_empty) {
                        *reasons.entry("missing_or_empty_answer_field".into()).or_default() += 1;
                    } else {
                        let visible = if let Some(needle) = needle {
                            !needle.is_empty() && front.contains(needle)
                        } else {
                            // A literal answer field embedded in answer-only output
                            // can appear among many options on the front. Exclude
                            // fields referenced only by FrontSide's question echo.
                            (!answer_only.is_empty() && front.contains(&answer_only))|| normalized_fields.iter().any(|(name, v)| answer_fields.contains(name) && v.chars().count() >= 3 && answer_only.contains(v) && front.contains(v))
                        };
                        if visible {
                            issues.push("answer_visible_on_front");
                        }
                    }
                }
                _ => (),
            }
        }
        if !checks.is_empty() && issues.is_empty() {
            if answer_missing {
                unreliable += 1;
                *reasons.entry("missing_or_empty_answer".into()).or_default() += 1;
            }
            continue;
        }
        let offset = matched;
        matched += 1;
        if offset >= observation.after as usize && matches.len() < limit {
            matches.push(json!(id.to_string()));
        }
        if examples.len() < 5 {
            let snippet = |s: &str| s.chars().take(240).collect::<String>();
            examples.push(json!({
                "card_id": id.to_string(), "note_id": nid.to_string(), "checks": issues, "front_text": snippet(&front), "back_text": snippet(&back), "answer_only_text": snippet(&answer_only)
            }));
        }
    }
    if observation.after as usize > matched {
        return Err(invalid());
    }
    let more = observation.after as usize + matches.len() < matched;
    let mut result = paged(backend, ctx, "audit_cards", &observation, matched, matches, more, "matching_card_ids")?;
    result["examined_count"] = json!(examined);
    result["matched_count"] = json!(matched);
    result["skipped_count"] = json!(skipped);
    result["unreliable_count"] = json!(unreliable);
    result["reliable_count"] = json!(examined-skipped-unreliable);
    result["reason_counts"] = json!(reasons);
    result["examples"] = json!(examples);
    result["answer_basis"] = json!(if args["answer_field"].is_string() {
        "explicit_named_field"
    } else {
        "answer_only_text_and_answer_side_fields"
    });
    result["rendering_basis"] = json!("static_text_cannot_determine_browser_visibility; media_not_played");
    Ok(result)
}

pub(crate) fn validate_note_arguments(args: &Value) -> Result<()> {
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
        let _scope = super::super::card_search::SearchScope::new(true);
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
