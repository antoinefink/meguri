// SPDX-License-Identifier: MIT
//! Read-only diagnostics for exact deck and template terms. Catalog resolution
//! is separate from card matching: valid selectors may match no cards.
use super::*;

const MAX_WARNINGS: usize = 8;
const MAX_SUGGESTIONS: usize = 5;
const MAX_DECKS: usize = 4096;
const MAX_TEMPLATES: usize = 4096;
const MAX_NAME_BYTES: usize = 4096;
const MAX_SCAN_BYTES: usize = 1024 * 1024;
const MAX_WARNING_BYTES: usize = 32 * 1024;

struct Missing {
    name: String,
    warning: Value,
}

fn display_name(name: &str) -> (String, bool) {
    let display = name.replace('\u{1f}', "::");
    let mut end = display.len().min(512);
    while !display.is_char_boundary(end) { end -= 1; }
    (display[..end].to_owned(), end != display.len())
}

pub(crate) fn attach(c: &Connection, args: &Value, result: &mut Value) -> Result<()> {
    let search = args["search"].as_str().unwrap_or("");
    if search.is_empty() && args["template_name"].as_str().is_none() { return Ok(()); }
    Backend::result_json(result)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_missing = std::collections::BTreeSet::new();
    let mut missing = Vec::new();
    let mut template_names = Vec::new();
    let mut seen_templates = std::collections::BTreeSet::new();
    let mut truncated = false;
    // Use the compiler's tokens, key escaping and normalized pattern. Never
    // interpret deck-looking text in query literals or rendered predicates.
    for token in lex(search)? {
        let (Token::Word(word) | Token::Literal(word)) = token else { continue; };
        let Some((key, value)) = split_key(&word) else { continue; };
        if key.eq_ignore_ascii_case("card") {
            if !value.is_empty() && !value.bytes().all(|b| b.is_ascii_digit()) {
                let name = template_term_name(value)?;
                if seen_templates.insert(unicase::UniCase::new(name.clone())) { template_names.push(name); }
            }
            continue;
        }
        if truncated || !key.eq_ignore_ascii_case("deck") { continue; }
        let value = value.nfc().collect::<String>();
        if matches!(value.as_str(), "*" | "current" | "filtered") { continue; }
        // Wildcards describe sets, not missing literal names. Do not introduce
        // a second pattern scan or suggest replacing their selection with IDs.
        let (expression, Some(name)) = deck_pattern(&value)? else { continue; };
        if !seen.insert(name.clone()) { continue; }
        super::super::super::bulk::check_deadline()?;
        // Both probes use idx_decks_name. Check the original regex too: the
        // index's Unicode full folding can equate more names than regex search.
        // The range preserves virtual parents even without a parent deck row.
        // This explicit guard also applies after audit/search_notes have
        // dropped their streaming scope. Keep bare indexed constraints.
        let bounded_name = format!("CASE WHEN octet_length(name)<={MAX_OBJECT_BYTES} THEN name ELSE mg_oversized(octet_length(name)) END");
        let exists: bool = c.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM decks WHERE name=?1 AND mg_pattern({bounded_name},?4)) OR EXISTS(SELECT 1 FROM decks WHERE name>=?2 AND name<?3 AND mg_pattern({bounded_name},?4))"),
            params![name, format!("{name}\u{1f}"), format!("{name} "), expression], |r| r.get(0),
        ).map_err(sql_error)?;
        if exists || !seen_missing.insert(unicase::UniCase::new(name.clone())) { continue; }
        if missing.len() == MAX_WARNINGS { truncated = true; continue; }
        let (display, shortened) = display_name(&name);
        missing.push(Missing { name, warning: json!({
            "code":"deck_not_found", "deck_name":display, "deck_name_truncated":shortened,
            "message":"This deck term does not resolve. Selection is unchanged, including under NOT or OR. Use a suggested full path or deck_id.",
            "suggestions":[], "suggestions_truncated":false
        }) });
    }
    // Structured template_name is already an exact bound value: do not apply
    // the expression parser's escaping, numeric ordinal rules or NFC to it.
    if let Some(name) = args["template_name"].as_str() {
        if seen_templates.insert(unicase::UniCase::new(name.to_owned())) { template_names.push(name.to_owned()); }
    }
    let mut warnings = deck_suggestions(c, missing)?;
    if !warnings.is_empty() { super::super::super::bulk::check_deadline()?; }
    let optional_templates = !template_names.is_empty();
    let (templates, template_truncated) = template_warnings(c, template_names, &warnings)?;
    warnings.extend(templates);
    if warnings.is_empty() && !template_truncated { return Ok(()); }
    // These tools currently have no top-level warnings. Preserve any future
    // producer warnings rather than replacing them at this seam.
    let original_count = result["warnings"].as_array().map_or(0, Vec::len);
    let mut candidate = result.clone();
    if let Some(existing) = candidate.get_mut("warnings") {
        existing.as_array_mut().ok_or_else(unsupported)?.extend(warnings);
    } else {
        candidate["warnings"] = json!(warnings);
    }
    if truncated { candidate["deck_warnings_truncated"] = json!(true); }
    if template_truncated { candidate["template_warnings_truncated"] = json!(true); }
    // Diagnostics are optional: preserve the complete existing page and cursor.
    // Drop added warnings until the envelope fits, even if no marker will fit.
    while super::super::super::size(&candidate)? > MAX_RESULT_BYTES {
        let warnings = candidate["warnings"].as_array_mut().ok_or_else(unsupported)?;
        if warnings.len() == original_count {
            return if optional_templates { Ok(()) } else { super::super::super::bulk::check_deadline() };
        }
        let template = warnings.pop().is_some_and(|warning| warning["code"] == "template_not_found");
        candidate[if template { "template_warnings_truncated" } else { "deck_warnings_truncated" }] = json!(true);
    }
    *result = candidate;
    if optional_templates { Ok(()) } else { super::super::super::bulk::check_deadline() }
}

fn deck_suggestions(c: &Connection, mut missing: Vec<Missing>) -> Result<Vec<Value>> {
    let mut warnings = Vec::new();
    if missing.is_empty() { return Ok(warnings); }
    let mut bytes = missing.len() + 2 + missing.iter().map(|m| super::super::super::size(&m.warning)).collect::<Result<Vec<_>>>()?.into_iter().sum::<usize>();
    let mut scan_bytes = 0usize;
    let mut limited = false;
    // Only unresolved literal terms reach this bounded, shared suggestion pass.
    // Guard text in SQL before transferring it across the SQLite boundary.
    let mut q = c.prepare(&format!(
        "SELECT id,octet_length(name),CASE WHEN octet_length(name)<={MAX_NAME_BYTES} THEN name END FROM decks ORDER BY id LIMIT {}", MAX_DECKS + 1
    )).map_err(sql_error)?;
    let mut rows = q.query([]).map_err(sql_error)?;
    let mut count = 0;
    while let Some(row) = rows.next().map_err(sql_error)? {
        super::super::super::bulk::check_deadline()?;
        count += 1;
        if count > MAX_DECKS { limited = true; break; }
        let n = usize::try_from(row.get::<_, i64>(1).map_err(sql_error)?).map_err(|_| unsupported())?;
        if n > MAX_NAME_BYTES { limited = true; continue; }
        scan_bytes = scan_bytes.saturating_add(n);
        if scan_bytes > MAX_SCAN_BYTES { limited = true; break; }
        charge_input(n)?;
        let name: String = row.get(2).map_err(sql_error)?;
        let leaf = name.rsplit('\u{1f}').next().unwrap_or(&name);
        for entry in &mut missing {
            let wanted = entry.name.rsplit('\u{1f}').next().unwrap_or(&entry.name);
            if unicase::UniCase::new(leaf) != unicase::UniCase::new(wanted) { continue; }
            let suggestion = json!({"deck_name":name.replace('\u{1f}',"::"), "deck_id":row.get::<_,i64>(0).map_err(sql_error)?.to_string()});
            let extra = super::super::super::size(&suggestion)? + 1;
            if entry.warning["suggestions"].as_array().ok_or_else(unsupported)?.len() == MAX_SUGGESTIONS
                || bytes.saturating_add(extra) > MAX_WARNING_BYTES {
                entry.warning["suggestions_truncated"] = json!(true);
                continue;
            }
            bytes += extra;
            entry.warning["suggestions"].as_array_mut().ok_or_else(unsupported)?.push(suggestion);
        }
    }
    for mut entry in missing {
        if limited { entry.warning["suggestions_truncated"] = json!(true); }
        warnings.push(entry.warning);
    }
    Ok(warnings)
}

fn template_warnings(c: &Connection, names: Vec<String>, existing: &[Value]) -> Result<(Vec<Value>, bool)> {
    let started = super::super::super::bulk::scan_started();
    template_warnings_with_budget(c, names, existing, || {
        // Leave time for the response envelope and the native request's final
        // checks. Never replace its SQLite instruction/deadline handler.
        template_time_left(started.elapsed())
            && !super::super::super::bulk::sqlite_reserve_low()
            && super::super::super::bulk::check_deadline().is_ok()
    })
}

fn template_time_left(elapsed: std::time::Duration) -> bool {
    // Use the shortest caller's deadline; longer searches keep their full
    // selection budget even after optional template diagnostics stop.
    elapsed.as_millis() < u128::from(super::super::super::history::WORK_MILLIS - 1000)
}

fn template_warnings_with_budget(c: &Connection, names: Vec<String>, existing: &[Value], mut time_left: impl FnMut() -> bool) -> Result<(Vec<Value>, bool)> {
    if names.is_empty() { return Ok((vec![], false)); }
    if !time_left() { return Ok((vec![], false)); }
    // One bounded catalog pass, names only. Any incomplete or malformed catalog
    // suppresses template diagnostics: it cannot establish a missing name.
    let mut q = c.prepare(&format!(
        "SELECT CASE WHEN typeof(name)='text' AND octet_length(name)<={MAX_NAME_BYTES} THEN name END FROM templates ORDER BY ntid,ord LIMIT {}", MAX_TEMPLATES + 1
    )).map_err(sql_error)?;
    let mut rows = q.query([]).map_err(sql_error)?;
    let mut catalog = Vec::new();
    let mut scan_bytes = 0usize;
    loop {
        if !time_left() { return Ok((vec![], false)); }
        let Some(row) = rows.next().map_err(sql_error)? else { break; };
        if catalog.len() == MAX_TEMPLATES { return Ok((vec![], false)); }
        let Ok(Some(name)) = row.get::<_, Option<String>>(0) else { return Ok((vec![], false)); };
        scan_bytes = scan_bytes.saturating_add(name.len());
        if scan_bytes > MAX_SCAN_BYTES { return Ok((vec![], false)); }
        // Optional diagnostics use their independent scan budget, so a valid
        // read near its cumulative input limit still succeeds.
        catalog.push(name);
    }
    let mut warnings = Vec::new();
    let mut bytes = super::super::super::size(&existing)?;
    let mut truncated = false;
    for name in names {
        if !time_left() { return Ok((vec![], false)); }
        let mut found = false;
        for stored in &catalog {
            if !time_left() { return Ok((vec![], false)); }
            if unicase::UniCase::new(stored.as_str()) == unicase::UniCase::new(name.as_str()) { found = true; break; }
        }
        if found { continue; }
        if warnings.len() == MAX_WARNINGS { truncated = true; break; }
        let mut warning = json!({"code":"template_not_found", "template_name":name,
            "message":format!("No template named {name:?}. Use the full template name or a one-based number (for example, card:3). Selection is unchanged, including under NOT or OR."),
            "suggestions":[], "suggestions_truncated":false});
        let required = super::super::super::size(&warning)? + 1;
        if bytes.saturating_add(required) > MAX_WARNING_BYTES { truncated = true; break; }
        bytes += required;
        let wanted = regex::RegexBuilder::new(&regex::escape(&name)).case_insensitive(true).build().map_err(|_| unsupported())?;
        let mut suggested = std::collections::BTreeSet::new();
        for stored in &catalog {
            if !time_left() { return Ok((vec![], false)); }
            let key = unicase::UniCase::new(stored.as_str());
            if !wanted.is_match(stored) || suggested.contains(&key) { continue; }
            let suggestion = json!({"template_name":stored});
            let extra = super::super::super::size(&suggestion)? + 1;
            let suggestions = warning["suggestions"].as_array_mut().ok_or_else(unsupported)?;
            if suggestions.len() == MAX_SUGGESTIONS || bytes.saturating_add(extra) > MAX_WARNING_BYTES {
                warning["suggestions_truncated"] = json!(true);
                continue;
            }
            bytes += extra;
            suggested.insert(key);
            suggestions.push(suggestion);
        }
        warnings.push(warning);
    }
    if !time_left() { return Ok((vec![], false)); }
    Ok((warnings, truncated))
}

#[cfg(test)]
mod tests;
