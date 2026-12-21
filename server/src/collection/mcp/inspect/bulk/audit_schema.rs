// SPDX-License-Identifier: MIT
use super::*;
pub(super) const DESCRIPTION: &str = "Native read-only card audit; all supplied selection and rendered predicates are ANDed, checks are ORed. Default check answer_visible_on_front applies only without rendered predicates. Inert HTML/CSS text only: no scripts, media fetching or browser layout. Static display:none, visibility:hidden/collapse, opacity:0, content-visibility:hidden, hidden attributes and closed details exclude matching subtrees from visible text. Opt-in answer_hidden_on_front checks their hidden front text separately; distinct concealed roots, visible content and inert metadata split hidden runs while nested inline text stays joined. Both exposure checks may be combined; check_counts counts each independently and check_exclusion_counts gives answer-check exclusion reasons, including when another ORed check matches; unsupported/dynamic visibility is excluded with reasons. Normalization strips markup, collapses spaces and uses NFC. case_sensitive defaults false, accent_sensitive true. whole_word defaults true for answer exposure (including short answers), false for unrelated queries/comparisons; explicit false enables substring exposure; word boundaries use Unicode letters/marks/numbers. These options apply to answer exposure, literal/regex rendered queries, rendered comparisons and named field comparisons; field_regex uses case/accent options. Lengths count normalized Unicode scalars. Comparisons require nonempty operands even when negated. Use left/right sides front/back/answer_only OR left_field/right_field, exclusively; CSS selectors only accompany sides. back includes FrontSide; answer_only suppresses its echo. Selectors support tag, #id, .class, compounds and descendant chains only. answer_field or answer_fields template-name mapping explicitly selects answers; unmapped templates are uncovered exclusions. Alternatively answer_selector selects exactly one nonempty visible element on rendered answer_only (exclusive with fields, same CSS subset as front_selector); missing, empty or ambiguous explicit selections are exclusions. Otherwise infer a unique nonempty .answer element, else complete answer-only text, never arbitrary field fragments. Inference has no minimum answer length. For explanations or ambiguous layouts, supply explicit fields or answer_selector. front_selector restricts both answer checks. Evidence answer_source identifies explicit fields/selectors or inferred element/complete text; answer_source_counts aggregates those choices across evaluated answer checks, including zero-match fallbacks. include_details adds paginated evidence with normalized matched text/context; examples default 5 (0 disables). page_mode matched (default) pages IDs/details, excluded pages skipped/unreliable IDs and reasons. Exact totals and optional group_by deck/template/note_type/reason cover the entire selection, including exclusions. Groups fail above 512 buckets or output budget, never truncate. Pages obey byte limits; repeat identical arguments with next_cursor (revision/time/selector bound). Max 50000 candidates, 128 MiB working set (per-card note/render/predicate scratch plus retained IDs/caches; cumulative stored/expanded input may exceed it), 16 MiB transient DOM per card, bounded per-card parser/selector/regex work, 60 seconds/300M SQLite instructions; limits fail without partial totals; errors report fully examined candidates, never an extrapolated match count. Narrow the deck/search/note bounds or simplify rendered predicates on a limit error; reducing page/example limits only reduces output work. Findings are review candidates, not browser visibility guarantees.";

pub(super) fn schema() -> Value {
    let mut out = selector();
    let p = &mut out["properties"];
    p["checks"] = json!({"type":"array","minItems":1,"maxItems":5,"uniqueItems":true,
        "items":{"type":"string","enum":["answer_visible_on_front","answer_hidden_on_front","empty_front","empty_back","missing_fields"]}});
    p["answer_field"] = text_schema(1024);
    p["answer_field"]["description"] = json!("Explicit stored answer field; exclusive with answer_fields and answer_selector. Missing/empty fields exclude the answer checks.");
    p["answer_selector"] = text_schema(256);
    p["answer_selector"]["description"] = json!("CSS selector on rendered answer_only, using the same tag/id/class/descendant subset as front_selector. Requires exactly one nonempty visible element; missing, empty or ambiguous selections exclude the answer checks. Exclusive with answer_field and answer_fields.");
    p["answer_fields"] = json!({"type":"object","maxProperties":128,
        "propertyNames":text_schema(1024),"additionalProperties":text_schema(1024),
        "description":"Exact template name to answer field mapping; exclusive with answer_field and answer_selector. Missing mappings are uncovered exclusions."});
    p["missing_fields"] = json!({"type":"array","minItems":1,"maxItems":32,"uniqueItems":true,"items":text_schema(1024)});
    for (name, default) in [("case_sensitive",false),("accent_sensitive",true),("include_details",false)] {
        p[name] = json!({"type":"boolean","default":default});
    }
    p["whole_word"] = json!({"type":"boolean","description":"Require boundaries outside Unicode letters, marks and numbers. Omitted: true for answer_visible_on_front and answer_hidden_on_front, including short answers; false for rendered queries/comparisons and field comparisons. Explicit false enables substring exposure; explicit true applies boundaries to all these matches, including negation."});
    p["case_sensitive"]["description"] = json!("Preserve text case for audit matching; default false uses Unicode simple case folding. Does not change collection search expression semantics or CSS selectors.");
    p["accent_sensitive"]["description"] = json!("Default true preserves accents. False removes decomposed combining marks before audit matching; NFC is restored. Does not change CSS selectors or collection search expressions.");
    p["include_details"]["description"] = json!("Add details for the matched page: card/note IDs and evidence (normalized matched text, source, field when known, context, actual Unicode whole_word boundaries (null without a match span) and explicit text_truncated flags). Incompatible with page_mode excluded, which always returns reasons.");
    p["example_limit"] = json!({"type":"integer","minimum":0,"maximum":20,"default":5});
    p["front_selector"] = text_schema(256);
    p["front_selector"]["description"] = json!("Restrict visible and hidden answer exposure checks to selected front subtrees. Same CSS subset as answer_selector.");
    p["page_mode"] = json!({"type":"string","enum":["matched","excluded"],"default":"matched"});
    p["group_by"] = json!({"type":"string","enum":["deck","template","note_type","reason"],
        "description":"Aggregate the complete result set by this dimension, including matched and excluded counts. Reason buckets can overlap. At most 512 buckets; excess fails without truncation."});
    p["rendered_queries"] = json!({"type":"array","maxItems":16,"items":object(json!({
        "side":rendered_side_schema(),"pattern":text_schema(4096),"selector":text_schema(256),
        "regex":{"type":"boolean","default":false}}), &["side","pattern"])});
    p["rendered_comparisons"] = json!({"type":"array","maxItems":16,"items":object(json!({
        "left":rendered_side_schema(),"right":rendered_side_schema(),
        "left_field":text_schema(1024),"right_field":text_schema(1024),
        "left_selector":text_schema(256),"right_selector":text_schema(256),
        "operator":{"type":"string","enum":["contains","equals","starts_with","ends_with"]},
        "negate":{"type":"boolean","default":false}}), &["operator"]),
        "description":"Each operand requires exactly one side or stored field. A selector requires its corresponding side. Empty operands never match, including negation."});
    p["rendered_lengths"] = json!({"type":"array","maxItems":16,"items":object(json!({
        "side":rendered_side_schema(),"operator":{"type":"string","enum":["=","!=","<","<=",">",">="]},
        "value":{"type":"integer","minimum":0,"maximum":1000000}}), &["side","operator","value"])});
    // Audit field comparisons share matching options and nonempty semantics.
    p["field_comparisons"]["items"]["properties"]["operator"] = json!({"type":"string","enum":["contains","equals","starts_with","ends_with"]});
    p["field_comparisons"]["items"]["properties"]["negate"] = json!({"type":"boolean","default":false});
    p["limit"] = json!({"type":"integer","minimum":1,"maximum":PAGE,"default":PAGE});
    p["cursor"] = text_schema(2048);
    out
}

pub(crate) fn validate_audit_arguments(args: &Value) -> Result<()> {
    let checks = audit_checks(args);
    for key in ["answer_field","answer_fields","answer_selector","front_selector"] {
        if args.get(key).is_some() && !checks.iter().any(|check| matches!(*check,"answer_visible_on_front" | "answer_hidden_on_front")) { return Err(invalid()); }
    }
    if args.get("answer_field").is_some() && args.get("answer_fields").is_some() { return Err(invalid()); }
    if args.get("answer_selector").is_some() && (args.get("answer_field").is_some() || args.get("answer_fields").is_some()) { return Err(invalid()); }
    if args["answer_fields"].as_object().is_some_and(|map| map.is_empty()) { return Err(invalid()); }
    if args.get("missing_fields").is_some() && !checks.contains(&"missing_fields") { return Err(invalid()); }
    if args["page_mode"] == "excluded" && args["include_details"] == true { return Err(invalid()); }
    rendered::RenderedFilters::new(args)?;
    for key in ["front_selector","answer_selector"] {
        if let Some(selector) = args[key].as_str() { visible::Selector::parse(selector)?; }
    }
    Ok(())
}
