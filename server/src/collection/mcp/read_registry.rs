// SPDX-License-Identifier: MIT
//! M10–M11 read discovery and strict, shared input admission.
use super::*;
use serde_json::{Value, json};

pub(super) fn id() -> Value {
    json!({"type":"string","pattern":"^[1-9][0-9]{0,18}$","maxLength":19,
        "description":"Positive decimal ID, at most 9223372036854775807."})
}
fn integer(min: i64, max: i64) -> Value { json!({"type":"integer","minimum":min,"maximum":max}) }
fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn page(mut properties: Value, required: &[&str]) -> Value {
    properties["limit"]=json!({"type":"integer","minimum":1,"maximum":50,"default":20});
    properties["cursor"]=json!({"type":"string","maxLength":2048}); object(properties,required)
}
pub(super) fn descriptors() -> Vec<(&'static str, &'static str, Value)> {
    let mut cards=json!({"note_id":id(),"home_deck_id":id(),"current_deck_id":id(),
        "note_type_id":id(),"template_ordinal":integer(0,499),"query":json!({"type":"string","minLength":1,"maxLength":1024}),"tag":json!({"type":"string","minLength":1,"maxLength":1024}),
        "state":{"type":"string","enum":["new","learning","review","relearning","suspended","buried"]},
        "flag":integer(0,7),"due_min":integer(i32::MIN as i64,i32::MAX as i64),
        "due_max":integer(i32::MIN as i64,i32::MAX as i64),"interval_min":integer(0,u32::MAX as i64),
        "interval_max":integer(0,u32::MAX as i64),"lapses_min":integer(0,u32::MAX as i64),
        "lapses_max":integer(0,u32::MAX as i64)});
    // Descendant expansion is deliberately unavailable in this bounded initial mode.
    cards["include_descendants"]=json!({"type":"boolean","enum":[false],"default":false});
    let proposal=object(json!({"deck_id":id(),"note_type_id":id(),"fields":{"type":"object",
        "maxProperties":128,"propertyNames":{"type":"string","minLength":1,"maxLength":4096},
        "additionalProperties":{"type":"string","maxLength":65536}},
        "tags":{"type":"array","maxItems":128,"items":json!({"type":"string","maxLength":1024})}}), &["deck_id","note_type_id","fields"]);
    vec![
        ("get_capabilities","Report available tools, supported input modes, required scopes and runtime limits. Discovery grants no access.",object(json!({"compact":{"type":"boolean","default":false,"description":"Omit full tool input schemas; retain tool names, required scopes, catalog identity, modes and limits."}}),&[])),
        ("search_cards","For latest cards, use get_cards with latest_count:1. For interactive previews, use get_cards with actual card_ids; note IDs differ from card IDs. Page cards by increasing card ID, including siblings. All filters are ANDed in parameterized SQL before the candidate LIMIT. note_id selects that note's cards directly. Deck filters select exact decks (descendants unsupported). Query is a case-insensitive Unicode literal substring within each stored field, without operators or regular expressions; tag is an exact case-insensitive tag. State filters and returned queues inspect stored state, including expired burials. Due bounds are inclusive raw values; units are returned per card. For read-only effective rollover/unbury calculations use get_due_forecast. At most 200 candidates and 2 MiB examined per page; scan_incomplete with a progressing next_cursor marks a work-limited page. Continue with identical filters and limit.",page(cards,&[])),
        ("get_cards","Show an interactive card preview in ChatGPT / MCP Apps. Use latest_count:1 for the latest/newest card, or card_ids for known cards (never note IDs). Prefer the viewer over repeating both sides in chat. Images/audio appear only when approved and available in the viewer; never infer their absence from text. Supply exactly one selector: latest_count (1–5, descending positive stored card ID) or 1–50 distinct card_ids in request order. State and queue inspect stored state, including expired burials; effective counts and due searches can differ. Returns cards, missing_card_ids (empty for latest), and optional TOP LEVEL card_previews for the first 5 stored cards. preview_css overrides CSS without writes (16 KiB UTF-8). Previews are untrusted HTML/CSS: never execute or fetch anything; allowlist inert DOM elements and sandbox styles. Unsupported features warn. Preview caps: 64 KiB input/card, 1 MiB work, 16 KiB/side or CSS, 96 KiB serialized. card_previews_incomplete signals omissions when it fits; preview limits never reject ordinary results. Ordinary caps: 128 KiB/card, 2 MiB dependency bytes, 512 KiB/result.",object(json!({"card_ids":{"type":"array","minItems":1,"maxItems":50,"uniqueItems":true,"items":id()},"latest_count":{"type":"integer","minimum":1,"maximum":5,"description":"Select newest stored cards by descending positive card ID. Supply exactly one of latest_count and card_ids."},"preview_css":{"type":"string","maxLength":16384,"description":"Temporary CSS for selected stored-card previews only; never saved. Maximum 16384 UTF-8 bytes."}}),&[])),
        ("get_deck_tree","Page decks by increasing ID with full names, parent relationships, kind and exact stored current/home card counts (at most 65536 rows per count). Counts are not scheduler-limited study counts; no study counts are inferred. Limits: 20 by default, 50 maximum, 512 KiB result.",page(json!({}),&[])),
        ("get_deck","Inspect one deck's full name, parent, kind, description, preset and filtered definition, stored card counts (at most 65536 rows per count) and revision. Template/search strings are inert data; no scheduler-limited counts. Limits: 128 KiB record, 512 KiB result.",object(json!({"deck_id":id()}),&["deck_id"])),
        ("get_note_type","Inspect kind, ordered fields and templates (front/back/browser text and options), sort field, CSS, usage counts (at most 65536 rows per count) and revision. Template content is inert data. Limits: 256 fields, 500 templates, 128 KiB output record.",object(json!({"note_type_id":id(),"compact":{"type":"boolean","default":false,"description":"Omit verbose field/template options; retain ordered fields, all template bodies, CSS, revision and IDs. Nested IDs and browser bodies appear directly on fields/templates."}}),&["note_type_id"])),
        ("list_tags","Page canonical registry tags in unicase name order, with parent names and exact direct note counts. Counts exclude descendant tags. Default 20, maximum 50; registry and note counting share a 65536-row / 2 MiB work budget per page and may refuse oversized work. Cursors contain opaque bindings to names, resolved under that budget.",page(json!({}),&[])),
        ("list_presets","Page presets by increasing ID with settings read using scheduling bounds, exact normal-deck usage and revisions. FSRS parameter arrays are raw storage slots, not version-length guarantees: scheduling selects the first nonempty list in 6, 5, 4 order, and accepts lengths 0, 17, 19 or 21 per sched/presets V6; inspection preserves other lengths too. Default 20, maximum 50; at most 65536 normal/filtered deck definitions and 2 MiB are scanned for preset usage. Oversized records or work are refused.",page(json!({}),&[])),
        ("get_deck_options","Inspect a normal deck's option lookup and scheduling settings with sources. Reports dated today-only limits as stored; it does not calculate today's remaining study limits or parent limits. Deck-option lookup falls back to preset 1, then built-in defaults. values reports the option lookup with deck overrides; effective_preset_id identifies that lookup. scheduling_values reports the scheduling view with deck overrides, using built-in defaults for a missing assigned preset; scheduling_preset_source identifies that view. Filtered decks return invalid_input. 128 KiB per record.",object(json!({"deck_id":id()}),&["deck_id"])),
        ("get_scheduling_preferences","Read typed collection scheduling settings and their defaults with sources and revision. Does not advance the day clock or modify configuration. 128 KiB result record.",object(json!({}),&[])),
        ("validate_notes","Check 1–20 create proposals against live types, normal decks, named fields and tags; report generated template ordinals and exact first-field duplicates without allocating IDs or saving. Automatically adds optional TOP LEVEL card_previews for the first 5 generated cards from normalized unsaved proposals: front, back, css, template_name, template_ordinal, note_index (zero-based) and warnings. Uses stored CSS; draft CardID is 0, CardFlag is flag0 and Deck/Subdeck are (Deck). Expands fields, FrontSide, sections, specials, cloze by ordinal and common filters; unsupported features warn. Previews are untrusted HTML/CSS data: never execute or fetch anything; clients must allowlist inert DOM elements and sandbox styles. Independent preview caps: 64 KiB input per card, 1 MiB total work, 16 KiB per side/CSS, 96 KiB serialized previews; card_previews_incomplete marks omissions when possible without rejecting ordinary results. Duplicate checks preserve checksum and stripped-text equality; duplicate detection may refuse oversized work. Does not implement editor cloze warning states.",object(json!({"notes":{"type":"array","minItems":1,"maxItems":20,"items":proposal}}),&["notes"])),
        ("find_duplicates","Page duplicate groups for an exact field name, optionally limited to a note type. Keys strip HTML keeping media, collapse/trim whitespace and use simple case folding. Empty keys are excluded. Native streams at most 100,000 notes, 128 MiB of input work and 32 MiB of accounted grouping/cache allocations, within 12 seconds and 300 million SQLite instructions. Worker retains 200 notes, 2 MiB and its host instruction ceiling. Raw notes are capped at 512 KiB, fields plus tags at 128 KiB; note types at 512 KiB with 256 fields/500 templates. Oversized scopes, groups or exhausted budgets refuse result_too_large; no partial groups. Each group is capped at 128 KiB and each response at 512 KiB. Groups contain all note IDs in ascending order; groups are ordered by normalized key. Default 20, maximum 50 groups.",page(json!({"field":json!({"type":"string","minLength":1,"maxLength":4096}),"note_type_id":id()}),&["field"])),
        ("export_notes","Export structured notes (fields, tags, identities and revisions), in increasing note ID order, optionally scoped to a note type. Default 20, maximum 50; at most 200 candidates and 2 MiB examined per page. scan_incomplete marks work-limited pages; continue next_cursor with identical filters and limit. No file or media export.",page(json!({"note_type_id":id()}),&[])),
    ]
}

/// The registry is shared by transport discovery, authorization and dispatch.
impl Backend {
    /// Project only after constructing the complete runtime catalog: its
    /// fingerprint identifies discovery, independently of response verbosity.
    pub fn capabilities_output(mut value: Value, compact: bool) -> Result<Value> {
        if compact {
            if let Some(tools) = value.get_mut("tools").and_then(Value::as_array_mut) {
                for tool in tools {
                    if let Some(tool) = tool.as_object_mut() { tool.remove("input_schema"); }
                }
            }
        }
        Self::result_json(&value)?;
        Ok(value)
    }

    pub fn read_descriptors() -> Vec<(&'static str, &'static str, Value)> {
        let mut out=descriptors(); out.extend(super::history::descriptors());
        #[cfg(meguri_native_server)]
        {
            let simple = out.iter().find(|(name,_,_)| *name == "search_cards").expect("card schema").2.clone();
            out.retain(|(name,_,_)| *name != "search_cards");
            let mut native = super::card_search::descriptors();
            let cards = &mut native.iter_mut().find(|(name,_,_)| *name == "search_cards").expect("native card schema").2;
            for (key,value) in simple["properties"].as_object().expect("card properties") {
                if cards["properties"].get(key).is_none() { cards["properties"][key] = value.clone(); }
            }
            cards["properties"]["deck_id"] = id();
            cards["properties"]["include_descendants"] = json!({"type":"boolean","default":true});
            out.extend(native);
            out.extend(super::bulk::descriptors());
            for (name,description,_) in &mut out {
                if *name == "export_notes" { *description = "Export full structured notes with tags and edit revisions, optionally scoped to note_type_id; 20 default/50 maximum, next_cursor with identical filters on work-limited pages. For compact projections use search_notes (up to 5000 rows); for JSONL/CSV use download_notes. Call get_capabilities and refresh the client tool list or reconnect if options are absent."; }
            }
        }
        out.extend(super::integrity::descriptors());
        out
    }
    pub fn validate_read(name: &str, args: &Value) -> Result<()> {
        if !args.is_object() || size(args)? > MAX_REQUEST_BYTES { return Err(invalid()); }
        if let Some((_,_,schema))=Self::read_descriptors().into_iter().find(|(n,_,_)|*n==name) {
            validate(&schema,args)?;
            #[cfg(meguri_native_server)]
            if name == "search_notes" {
                super::bulk::validate_note_arguments(args)?;
            }
            #[cfg(meguri_native_server)]
            if matches!(name,"search_notes"|"search_cards"|"audit_cards")
                && args.get("include_descendants").is_some() && args.get("deck_id").is_none()
                && !(name=="search_cards" && args["include_descendants"]==false && !super::card_search::compact_cards(args)) {return Err(invalid());}
            #[cfg(meguri_native_server)]
            if name == "audit_cards" {
                super::bulk::validate_audit_arguments(args)?;
            }
            #[cfg(meguri_native_server)]
            if name == "search_cards" && args["descending"] == true && args.get("numeric_sort_field").is_none() { return Err(invalid()); }
            #[cfg(meguri_native_server)]
            if matches!(name,"search_notes"|"audit_cards") {
                if args.get("note_id_after").zip(args.get("note_id_before")).is_some_and(|(a,b)|a.as_str().and_then(|s|s.parse::<i64>().ok())>=b.as_str().and_then(|s|s.parse::<i64>().ok())) {return Err(invalid());}
            }
            if name=="get_cards" && args.get("card_ids").is_some()==args.get("latest_count").is_some() {return Err(invalid());}
            for (lo,hi) in [("due_min","due_max"),("interval_min","interval_max"),("lapses_min","lapses_max")] {
                if args.get(lo).zip(args.get(hi)).is_some_and(|(a,b)|a.as_i64()>b.as_i64()) { return Err(invalid()); }
            }
            if name=="search_cards" && args["tag"].as_str().is_some_and(|tag|write::normalize_tag(tag).len()>1024) {return Err(invalid());}
            if args["include_descendants"]==true && args.get("deck_id").is_none() {return Err(invalid());}
            if matches!(name,"get_card_history"|"get_review_history") {
                let start=args["start_time_ms"].as_str().map(|s|s.parse::<i64>()).transpose().map_err(|_|invalid())?.unwrap_or(0);
                let end=args["end_time_ms"].as_str().map(|s|s.parse::<i64>()).transpose().map_err(|_|invalid())?;
                if end.is_some_and(|end|end<=start) {return Err(invalid());}
            }
            Ok(())
        } else { Err(invalid()) }
    }
    /// A duplicate-preserving byte boundary for callers outside the HTTP adapter.
    pub fn parse_read(bytes: &[u8]) -> Result<Value> {
        if bytes.len()>MAX_REQUEST_BYTES { return Err(invalid()); }
        super::read_json::parse(bytes).map_err(|_|invalid())
    }
}
pub(super) fn validate(schema: &Value, value: &Value) -> Result<()> {
    let good=match schema["type"].as_str() {
        Some("object") => value.as_object().is_some_and(|v| {
            if schema["maxProperties"].as_u64().is_some_and(|n|v.len() as u64>n) {return false;}
            if schema["required"].as_array().is_some_and(|r|r.iter().any(|k|k.as_str().is_none_or(|k|!v.contains_key(k)))) {return false;}
            v.iter().all(|(k,x)| {
                if let Some(names)=schema.get("propertyNames") { if validate(names,&Value::String(k.clone())).is_err() {return false;} }
                match schema["properties"].get(k) {
                    Some(s)=>validate(s,x).is_ok(),
                    None if schema["additionalProperties"].is_object()=>validate(&schema["additionalProperties"],x).is_ok(),
                    _=>false,
                }
            })
        }),
        Some("array")=>value.as_array().is_some_and(|a| {
            !schema["minItems"].as_u64().is_some_and(|n|(a.len() as u64)<n)
                && !schema["maxItems"].as_u64().is_some_and(|n|a.len() as u64>n)
                && (!schema["uniqueItems"].as_bool().unwrap_or(false) || a.iter().enumerate().all(|(i,x)|!a[..i].contains(x)))
                && a.iter().all(|x|validate(&schema["items"],x).is_ok())
        }),
        Some("string")=>value.as_str().is_some_and(|s| {
            !schema["minLength"].as_u64().is_some_and(|n|(s.len() as u64)<n)
                && !schema["maxLength"].as_u64().is_some_and(|n|s.len() as u64>n)
                && (schema.get("pattern").is_none() || decimal_pattern(schema,s))
        }),
        Some("number")=>value.as_f64().is_some_and(|n|n.is_finite() && schema["minimum"].as_f64().is_none_or(|lo|n>=lo) && schema["maximum"].as_f64().is_none_or(|hi|n<=hi)),
        Some("integer")=>value.as_i64().is_some_and(|n|schema["minimum"].as_i64().is_none_or(|lo|n>=lo) && schema["maximum"].as_i64().is_none_or(|hi|n<=hi)),
        Some("boolean")=>value.is_boolean(),
        _=>false,
    };
    if !good || schema["enum"].as_array().is_some_and(|allowed|!allowed.contains(value)) { Err(invalid()) } else { Ok(()) }
}

// Every patterned read input is a decimal identity or timestamp. Timestamp
// bounds permit exactly "0"; identities retain their positive canonical form.
fn decimal_pattern(schema:&Value,s:&str)->bool {
    let zero_allowed=schema["pattern"]=="^(0|[1-9][0-9]{0,18})$";
    (zero_allowed && s=="0") || (!s.starts_with('0') && input::id(s).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_runtime_catalog_preserves_runtime_scopes_limits_and_fingerprint() {
        let descriptors=vec![json!({"name":"generated_read","inputSchema":{"type":"object"},
            "securitySchemes":[{"scopes":["collection:read"]}]}),
            json!({"name":"generated_write","inputSchema":{"type":"object"},
                "securitySchemes":[{"scopes":["collection:read","collection:write"]}]})];
        for granted in [&["collection:read"][..],&["collection:read","collection:write"][..]] {
            let full=Backend::runtime_capabilities(descriptors.clone(),granted,false);
            let compact=Backend::capabilities_output(full.clone(),true).unwrap();
            for key in ["catalog","granted_scopes","modes","limits"] {assert_eq!(compact[key],full[key]);}
            assert_eq!(compact["tools"],json!([
                {"name":"generated_read","required_scopes":["collection:read"]},
                {"name":"generated_write","required_scopes":["collection:read","collection:write"]}]));
            let mut changed=descriptors.clone();changed[0]["inputSchema"]["description"]=json!("new option");
            assert_ne!(Backend::runtime_capabilities(changed,granted,false)["catalog"]["fingerprint"],compact["catalog"]["fingerprint"]);
        }
        let oversized=json!({"tools":[],"limits":{"generated":"x".repeat(MAX_RESULT_BYTES)}});
        for compact in [false,true] {assert_eq!(Backend::capabilities_output(oversized.clone(),compact).unwrap_err().code,"result_too_large");}
    }

    #[test]
    fn history_admission_validates_types_ranges_and_cross_fields_without_storage() {
        let max_limit=if cfg!(meguri_native_server) {500}else{50};
        for name in ["get_review_history","get_card_history"] {
            let base=if name=="get_card_history" {json!({"card_id":"9007199254740993"})} else {json!({})};
            Backend::validate_read(name,&base).unwrap();
            for extra in [json!({"start_time_ms":"0","end_time_ms":"1"}),
                json!({"start_time_ms":"9223372036854775806","end_time_ms":"9223372036854775807"}),
                json!({"deck_id":"9223372036854775807","include_descendants":true,"kind":0,"limit":50}),
                json!({"include_descendants":false}),json!({"limit":max_limit})] {
                let mut args=base.clone();args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                Backend::validate_read(name,&args).unwrap();
            }
            for extra in [json!({"unknown":1}),json!({"card_id":1}),json!({"card_id":"0"}),
                json!({"card_id":"01"}),json!({"deck_id":"9223372036854775808"}),
                json!({"start_time_ms":0}),json!({"start_time_ms":"00"}),json!({"start_time_ms":"-1"}),
                json!({"start_time_ms":"9223372036854775808"}),json!({"start_time_ms":null}),
                json!({"end_time_ms":"0"}),json!({"start_time_ms":"2","end_time_ms":"1"}),
                json!({"start_time_ms":"1","end_time_ms":"1"}),json!({"kind":1.0}),json!({"kind":6}),
                json!({"limit":0}),json!({"limit":max_limit+1}),json!({"cursor":null}),json!({"cursor":"c".repeat(2049)}),
                json!({"include_descendants":true}),json!({"deck_id":"1","include_descendants":1})] {
                let mut args=base.clone();args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
                assert_eq!(Backend::validate_read(name,&args).unwrap_err().code,"invalid_input","{name}: {extra}");
            }
        }
        assert!(Backend::validate_read("get_card_history",&json!({})).is_err());
        for name in ["get_collection_stats","get_study_activity","get_due_forecast"] {
            Backend::validate_read(name,&json!({"days":366,"deck_id":"1","include_descendants":true})).unwrap();
            for args in [json!({"days":0}),json!({"days":367}),json!({"days":1.0}),json!({"days":null}),
                json!({"include_descendants":true}),json!({"deck_id":"0"}),json!({"limit":1})] {
                assert_eq!(Backend::validate_read(name,&args).unwrap_err().code,"invalid_input");
            }
        }
        Backend::validate_read("get_sync_status",&json!({})).unwrap();
        assert!(Backend::validate_read("get_sync_status",&json!({"days":1})).is_err());
    }

    #[test]
    fn history_raw_admission_preserves_duplicate_member_evidence() {
        for raw in [br#"{"start_time_ms":"0","start_time_ms":"1"}"#.as_slice(),
            br#"{"deck_id":"1","include_descendants":false,"include_descendants":true}"#.as_slice()] {
            assert!(Backend::parse_read(raw).is_err());
        }
        let args=Backend::parse_read(br#"{"start_time_ms":"0","end_time_ms":"1"}"#).unwrap();
        Backend::validate_read("get_review_history",&args).unwrap();
    }
}
