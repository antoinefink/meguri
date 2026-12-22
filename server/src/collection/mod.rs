// SPDX-License-Identifier: MIT
pub mod model_adapter;
pub mod notes;
pub mod objects;
pub mod schema;
pub mod unicase;
pub(crate) mod session;
pub(crate) mod graves;
pub(crate) mod changes;
pub(crate) mod chunks;
pub(crate) mod sanity;
pub(crate) mod mcp;
pub mod validation;

/// Prepare at the statement's original first use, preserving error order.
fn prepare_once<'db, 'slot>(
    slot: &'slot mut Option<rusqlite::Statement<'db>>,
    db: &'db rusqlite::Connection,
    sql: &str,
) -> rusqlite::Result<&'slot mut rusqlite::Statement<'db>> {
    if slot.is_none() { *slot=Some(db.prepare(sql)?); }
    Ok(slot.as_mut().expect("statement just prepared"))
}

#[cfg(meguri_native_server)]
pub use mcp::safety;
