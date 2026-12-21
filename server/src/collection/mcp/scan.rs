// SPDX-License-Identifier: MIT
//! Native adapter seam for the explicitly detached, pinned read operations.
use super::*;
use serde_json::Value;

pub(crate) fn supports(name: &str, args: &Value) -> bool {
    match name {
        "audit_cards" => true,
        "search_notes" => bulk::compact_notes(args),
        "search_cards" => card_search::compact_cards(args),
        _ => false,
    }
}

pub(crate) fn begin(backend: &Backend, c: &Connection, ctx: &Context) -> Result<String> {
    if ctx.account.len() > 256 || ctx.publication.len() > 256 { return Err(unsupported()); }
    c.execute_batch("BEGIN DEFERRED").map_err(sql_error)?;
    // The first read establishes the committed snapshot; imported views and
    // triggers remain disabled by the adapter's schema::open_mcp connection.
    let version: i64 = c.query_row("SELECT ver FROM col WHERE id=1", [], |r| r.get(0)).map_err(sql_error)?;
    if version != 18 { return Err(unsupported()); }
    management::expected_revision(backend, c, ctx)
}

pub(crate) fn read(backend: &Backend, c: &Connection, ctx: &Context, name: &str, args: &Value) -> Result<Value> {
    Backend::validate_read(name, args)?;
    if !supports(name, args) { return Err(invalid()); }
    if ctx.account.len() > 256 || ctx.publication.len() > 256 { return Err(unsupported()); }
    let value = inspect::scan_read(backend, c, ctx, name, args)?;
    Backend::result_json(&value).map_err(bulk::with_audit_progress)?;
    bulk::check_deadline().map_err(bulk::with_audit_progress)?;
    Ok(value)
}
