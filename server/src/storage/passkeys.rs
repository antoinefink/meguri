// SPDX-License-Identifier: MIT
use super::{DataRoot, root::unavailable};
use crate::Result;
use rusqlite::Connection;

/// Startup and stopped recovery still see older metadata without these tables.
pub(crate) fn supported(c: &Connection) -> Result<bool> {
    Ok(c.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))? >= 9)
}
impl DataRoot {
    pub(crate) fn upgrade_passkeys(&self) -> Result<()> {
        let mut c = super::open(self.database(), false)?;
        let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version == 9 { return Ok(()); }
        if version != 8 { return Err(unavailable()); }
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("passkeys.sql"))?;
        crate::accounts::phase("passkey_migration_before_commit")?;
        tx.commit()?;
        self.check_initialized()
    }
}
