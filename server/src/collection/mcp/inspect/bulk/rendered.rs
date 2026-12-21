// SPDX-License-Identifier: MIT
use super::*;
use std::borrow::Cow;
use matching::{Matching, evidence};
use visible::{Document, Selector};

fn side(value: &Value) -> Result<usize> {
    match value.as_str() { Some("front") => Ok(0), Some("back") => Ok(1), Some("answer_only") => Ok(2), _ => Err(invalid()) }
}
fn side_name(side: usize) -> &'static str { ["front", "back", "answer_only"][side] }
struct Operand { side: Option<usize>, field: Option<String>, selector: Option<Selector> }
impl Operand {
    fn new(value: &Value, key: &str) -> Result<Self> {
        let field = value.get(format!("{key}_field")).and_then(Value::as_str).map(str::to_owned);
        let side = value.get(key).map(side).transpose()?;
        let selector = value.get(format!("{key}_selector")).and_then(Value::as_str).map(Selector::parse).transpose()?;
        if side.is_some() == field.is_some() || selector.is_some() && side.is_none() { return Err(invalid()); }
        Ok(Self { side, field, selector })
    }
    fn text<'a>(&self, documents: &[&Document; 3], sides: &'a [String; 3], fields: &'a BTreeMap<String, String>, options: Matching) -> Result<Cow<'a, str>> {
        Ok(if let Some(side) = self.side {
            if self.selector.is_some() { Cow::Owned(documents[side].text(self.selector.as_ref(), options)?) } else { Cow::Borrowed(&sides[side]) }
        } else { Cow::Borrowed(self.field.as_ref().and_then(|field| fields.get(field)).map_or("",String::as_str)) })
    }
    fn source(&self) -> &str { self.side.map_or("field", side_name) }
}
enum Query { Literal(String), Regex(Option<regex::Regex>) }
struct RenderedQuery { side: usize, selector: Option<Selector>, query: Query }
struct Comparison { left: Operand, right: Operand, op: String, negate: bool }
pub(super) struct RenderedFilters {
    options: Matching,
    queries: Vec<RenderedQuery>, comparisons: Vec<Comparison>, lengths: Vec<(usize, String, usize)>,
    field_regex: Vec<(String, regex::Regex)>, field_comparisons: Vec<(String, String, String, bool)>,
}
impl RenderedFilters {
    pub fn new(args: &Value) -> Result<Self> {
        let options = Matching::new(args);
        let mut out = Self { options, queries: vec![], comparisons: vec![], lengths: vec![], field_regex: vec![], field_comparisons: vec![] };
        if let Some(queries) = args["rendered_queries"].as_array() {
            for q in queries {
                let pattern = q["pattern"].as_str().ok_or_else(invalid)?;
                let query = if q["regex"] == true {
                    Query::Regex(rendered_regex(pattern, options)?)
                } else {
                    // Closing markup and sound directives can carry no visible
                    // text. A standalone tag can still be a literal search.
                    if (pattern.contains("</") || pattern.to_ascii_lowercase().contains("[sound:"))
                        && options.field(pattern).is_empty() { return Err(invalid()); }
                    let pattern = options.text(pattern);
                    if pattern.is_empty() { return Err(invalid()); }
                    Query::Literal(pattern)
                };
                out.queries.push(RenderedQuery { side: side(&q["side"])?,
                    selector: q["selector"].as_str().map(Selector::parse).transpose()?, query });
            }
        }
        if let Some(comparisons) = args["rendered_comparisons"].as_array() {
            for q in comparisons {
                out.comparisons.push(Comparison { left: Operand::new(q, "left")?, right: Operand::new(q, "right")?,
                    op: q["operator"].as_str().ok_or_else(invalid)?.into(), negate: q["negate"] == true });
            }
        }
        if let Some(lengths) = args["rendered_lengths"].as_array() {
            for q in lengths { out.lengths.push((side(&q["side"])?, q["operator"].as_str().ok_or_else(invalid)?.into(), q["value"].as_u64().ok_or_else(invalid)? as usize)); }
        }
        if let Some(filters) = args["field_regex"].as_array() {
            for q in filters { out.field_regex.push((q["field"].as_str().ok_or_else(invalid)?.into(), options.regex(q["pattern"].as_str().ok_or_else(invalid)?)?)); }
        }
        if let Some(filters) = args["field_comparisons"].as_array() {
            for q in filters { out.field_comparisons.push((q["left"].as_str().ok_or_else(invalid)?.into(), q["operator"].as_str().ok_or_else(invalid)?.into(), q["right"].as_str().ok_or_else(invalid)?.into(), q["negate"] == true)); }
        }
        Ok(out)
    }
    pub fn fields(&self) -> BTreeSet<String> {
        self.field_regex.iter().map(|(field, _)| field.clone())
            .chain(self.field_comparisons.iter().flat_map(|(left, _, right, _)| [left.clone(), right.clone()]))
            .chain(self.comparisons.iter().flat_map(|c| [c.left.field.clone(), c.right.field.clone()]).flatten()).collect()
    }
    pub fn fields_match(&self, fields: &BTreeMap<String, String>) -> bool {
        self.field_regex.iter().all(|(field, re)| fields.get(field).is_some_and(|text| !text.is_empty() && re.is_match(text)))
            && self.field_comparisons.iter().all(|(left, op, right, negate)| {
                fields.get(left).zip(fields.get(right)).is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && (*negate != self.options.find(a, b, op).is_some()))
            })
    }
    pub fn matches(&self, documents: &[&Document; 3], sides: &[String; 3], fields: &BTreeMap<String, String>, details: bool) -> Result<Option<Vec<Value>>> {
        let mut regex_work = 0usize;
        let mut evidence_out = vec![];
        for (index,q) in self.queries.iter().enumerate() {
            let text = if q.selector.is_some() { Cow::Owned(documents[q.side].text(q.selector.as_ref(), self.options)?) } else { Cow::Borrowed(sides[q.side].as_str()) };
            if text.is_empty() { return Ok(None); }
            let span = match &q.query {
                Query::Literal(pattern) => self.options.find(&text, pattern, "contains"),
                Query::Regex(re) => {
                    regex_work = regex_work.checked_add(text.len() + 1).ok_or_else(too_large)?;
                    if regex_work > 1_000_000 { return Err(too_large()); }
                    let Some(re) = re else { return Ok(None); };
                    if let Some(captures) = re.captures(&text) {
                        let m = captures.get(1).ok_or_else(unsupported)?;
                        Some((m.start(), m.end()))
                    } else { None }
                }
            };
            let Some(span) = span else { return Ok(None); };
            if details {
                let mut value = evidence("rendered_query", side_name(q.side), None, &text, Some(span), self.options);
                value["predicate_index"] = json!(index); value["regex"] = json!(matches!(q.query,Query::Regex(_)));
                evidence_out.push(value);
            }
        }
        for (index,q) in self.comparisons.iter().enumerate() {
            let left = q.left.text(documents, sides, fields, self.options)?;
            let right = q.right.text(documents, sides, fields, self.options)?;
            if left.is_empty() || right.is_empty() { return Ok(None); }
            let span = self.options.find(&left, &right, &q.op);
            if q.negate == span.is_some() { return Ok(None); }
            if details {
                let mut value = evidence("rendered_comparison", q.left.source(), q.left.field.as_deref(), &left, span, self.options);
                value["predicate_index"] = json!(index); value["operator"] = json!(q.op); value["negate"] = json!(q.negate);
                value["right_source"] = json!(q.right.source()); value["right_field"] = json!(q.right.field);
                value["right_text"] = json!(right.chars().take(240).collect::<String>());
                value["right_text_truncated"] = json!(right.chars().count() > 240);
                evidence_out.push(value);
            }
        }
        let mut lengths = [None; 3];
        for (side, op, value) in &self.lengths {
            let n = *lengths[*side].get_or_insert_with(|| sides[*side].chars().count());
            let matches = match op.as_str() { "=" => n == *value, "!=" => n != *value, "<" => n < *value, "<=" => n <= *value, ">" => n > *value, ">=" => n >= *value, _ => false };
            if !matches { return Ok(None); }
            if details {
                let mut item = evidence("rendered_length", side_name(*side), None, &sides[*side], None, self.options);
                item["length"] = json!(n); item["operator"] = json!(op); item["value"] = json!(value); evidence_out.push(item);
            }
        }
        if details {
            for (field, re) in &self.field_regex {
                if let Some(span) = re.find(&fields[field]) {
                    evidence_out.push(evidence("field_regex", "field", Some(field), &fields[field], Some((span.start(), span.end())), Matching { whole_word: false, ..self.options }));
                }
            }
            for (left, op, right, negate) in &self.field_comparisons {
                let mut value = evidence("field_comparison", "field", Some(left), &fields[left], self.options.find(&fields[left], &fields[right], op), self.options);
                value["operator"] = json!(op); value["negate"] = json!(negate); value["right_field"] = json!(right);
                evidence_out.push(value);
            }
        }
        Ok(Some(evidence_out))
    }
}

// Scan only consuming paths, retaining assertions and repetition bounds.
// Enforce both word boundaries in that same program, with evidence in group 1.
// Expansion is capped independently of the engine's compiled-size limit.
fn rendered_regex(pattern: &str, options: Matching) -> Result<Option<regex::Regex>> {
    let original = options.regex(pattern)?;
    let hir = regex_syntax::ParserBuilder::new().case_insensitive(!options.case_sensitive)
        .dot_matches_new_line(true).build().parse(original.as_str()).map_err(|_| invalid())?;
    if hir.properties().maximum_len() == Some(0) { return Ok(None); }
    let head = if options.whole_word { r"(?:\A|[^\p{L}\p{M}\p{N}])" } else { "" };
    let tail = if options.whole_word { r"(?:\z|[^\p{L}\p{M}\p{N}])" } else { "" };
    if hir.properties().minimum_len() != Some(0) {
        // Terminate a trailing verbose-mode line comment before our wrapper.
        return options.regex(&format!("{head}({pattern}){tail}"))
            .or_else(|_| options.regex(&format!("{head}({pattern}\n){tail}"))).map(Some);
    }
    let hir = without_captures(hir);
    let mut out = NonemptyPattern { text: String::new(), steps: 0 };
    out.emit(&hir, 0)?;
    // HIR already contains normalization and inline/global flags. Do not fold
    // its serialized Unicode class ranges through Matching::regex again.
    regex::RegexBuilder::new(&format!("{head}({}){tail}", out.text))
        .size_limit(256 * 1024).dfa_size_limit(256 * 1024).build()
        .map(Some).map_err(|_| too_large())
}
// Captures do not affect this search's language. Remove them before copying
// subexpressions so named groups cannot be declared twice by the expansion.
fn without_captures(hir: regex_syntax::hir::Hir) -> regex_syntax::hir::Hir {
    use regex_syntax::hir::{Hir, HirKind};
    match hir.into_kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Literal(literal) => Hir::literal(literal.0),
        HirKind::Class(class) => Hir::class(class),
        HirKind::Look(look) => Hir::look(look),
        HirKind::Capture(capture) => without_captures(*capture.sub),
        HirKind::Repetition(mut rep) => {
            rep.sub = Box::new(without_captures(*rep.sub));
            Hir::repetition(rep)
        }
        HirKind::Concat(parts) => Hir::concat(parts.into_iter().map(without_captures).collect()),
        HirKind::Alternation(parts) => Hir::alternation(parts.into_iter().map(without_captures).collect()),
    }
}
struct NonemptyPattern { text: String, steps: usize }
impl std::fmt::Write for NonemptyPattern {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.text.len() + text.len() > 32 * 1024 { return Err(std::fmt::Error); }
        self.text.push_str(text);
        Ok(())
    }
}
impl NonemptyPattern {
    fn emit(&mut self, hir: &regex_syntax::hir::Hir, depth: usize) -> Result<()> {
        use regex_syntax::hir::HirKind;
        use std::fmt::Write;
        self.steps += 1;
        if depth > 64 || self.steps > 16_384 { return Err(too_large()); }
        if hir.properties().minimum_len().is_some_and(|n| n > 0) {
            return write!(self, "(?:{hir})").map_err(|_| too_large());
        }
        self.write_str("(?:").map_err(|_| too_large())?;
        match hir.kind() {
            HirKind::Capture(capture) => self.emit(&capture.sub, depth + 1)?,
            HirKind::Alternation(parts) | HirKind::Concat(parts) => {
                let concat = matches!(hir.kind(), HirKind::Concat(_));
                let mut first = true;
                for (index, part) in parts.iter().enumerate().filter(|(_, p)| p.properties().maximum_len() != Some(0)) {
                    if !first { self.write_str("|").map_err(|_| too_large())?; }
                    first = false;
                    if concat {
                        for prefix in &parts[..index] { write!(self, "(?:{prefix})").map_err(|_| too_large())?; }
                    }
                    self.emit(part, depth + 1)?;
                    if concat {
                        for suffix in &parts[index + 1..] { write!(self, "(?:{suffix})").map_err(|_| too_large())?; }
                    }
                }
            }
            HirKind::Repetition(rep) => self.repeat(&rep.sub, rep.min, rep.max, rep.greedy, depth + 1)?,
            _ => return Err(unsupported()), // caller excludes assertion-only paths
        }
        self.write_str(")").map_err(|_| too_large())
    }
    fn repeat(&mut self, sub: &regex_syntax::hir::Hir, min: u32, max: Option<u32>, greedy: bool, depth: usize) -> Result<()> {
        use std::fmt::Write;
        self.steps += 1;
        if depth > 64 || self.steps > 16_384 { return Err(too_large()); }
        let next_max = max.map(|n| n - 1);
        self.write_str("(?:").map_err(|_| too_large())?;
        self.emit(sub, depth + 1)?;
        write!(self, "(?:{sub}){{{},", min.saturating_sub(1)).map_err(|_| too_large())?;
        if let Some(max) = next_max { write!(self, "{max}").map_err(|_| too_large())?; }
        self.write_str(if greedy { "}" } else { "}?" }).map_err(|_| too_large())?;
        // For required nullable repetitions, the consuming occurrence may
        // follow an assertion-only occurrence. Keep that prefix in context.
        if min > 0 && next_max != Some(0) {
            write!(self, "|(?:{sub})").map_err(|_| too_large())?;
            self.repeat(sub, min - 1, next_max, greedy, depth + 1)?;
        }
        self.write_str(")").map_err(|_| too_large())
    }
}
