// SPDX-License-Identifier: MIT
//! Read-only diagnostics for literal deck terms. Indexed resolution is separate
//! from card matching: an empty deck is still a successfully resolved selector.
use super::*;

const MAX_WARNINGS: usize = 8;
const MAX_SUGGESTIONS: usize = 5;
const MAX_DECKS: usize = 4096;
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
    let Some(search) = args["search"].as_str() else { return Ok(()); };
    Backend::result_json(result)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut seen_missing = std::collections::BTreeSet::new();
    let mut missing = Vec::new();
    let mut truncated = false;
    // Use the compiler's tokens, key escaping and normalized pattern. Never
    // interpret deck-looking text in query literals or rendered predicates.
    for token in lex(search)? {
        let (Token::Word(word) | Token::Literal(word)) = token else { continue; };
        let Some((key, value)) = split_key(&word) else { continue; };
        if !key.eq_ignore_ascii_case("deck") { continue; }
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
        if missing.len() == MAX_WARNINGS { truncated = true; break; }
        let (display, shortened) = display_name(&name);
        missing.push(Missing { name, warning: json!({
            "code":"deck_not_found", "deck_name":display, "deck_name_truncated":shortened,
            "message":"This deck term does not resolve. Selection is unchanged, including under NOT or OR. Use a suggested full path or deck_id.",
            "suggestions":[], "suggestions_truncated":false
        }) });
    }
    if missing.is_empty() { return Ok(()); }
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
    let mut warnings = Vec::new();
    for mut entry in missing {
        if limited { entry.warning["suggestions_truncated"] = json!(true); }
        warnings.push(entry.warning);
    }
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
    // Diagnostics are optional: preserve the complete existing page and cursor.
    // Drop added warnings until the envelope fits, even if no marker will fit.
    while super::super::super::size(&candidate)? > MAX_RESULT_BYTES {
        candidate["deck_warnings_truncated"] = json!(true);
        let warnings = candidate["warnings"].as_array_mut().ok_or_else(unsupported)?;
        if warnings.len() == original_count { return super::super::super::bulk::check_deadline(); }
        warnings.pop();
    }
    *result = candidate;
    super::super::super::bulk::check_deadline()
}

#[cfg(test)]
mod tests;
