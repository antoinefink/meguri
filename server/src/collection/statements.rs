// SPDX-License-Identifier: MIT
/// Prepare at the statement's original first use, preserving error order.
pub(crate) fn prepare_once<'db, 'slot>(
    slot: &'slot mut Option<rusqlite::Statement<'db>>,
    db: &'db rusqlite::Connection,
    sql: &str,
) -> rusqlite::Result<&'slot mut rusqlite::Statement<'db>> {
    if slot.is_none() { *slot=Some(db.prepare(sql)?); }
    Ok(slot.as_mut().expect("statement just prepared"))
}
