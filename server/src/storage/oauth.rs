// SPDX-License-Identifier: MIT
use super::{DataRoot, root::unavailable};
use crate::Result;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
impl DataRoot {
    pub(crate) fn upgrade_oauth(&self) -> Result<()> {
        self.check_initialized()?;
        let mut c = super::open(self.database(), false)?;
        let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if matches!(version, 4 | 5 | 6 | 7 | 8 | 9) {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch(include_str!("oauth-management.sql"))?;
            tx.execute_batch(include_str!("api-keys.sql"))?;
            tx.commit()?;
            return lift_grant_limit(&mut c);
        }
        if version != 3 { return Err(unavailable()); }
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("oauth.sql"))?;
        tx.execute_batch(include_str!("oauth-management.sql"))?;
        tx.execute_batch(include_str!("api-keys.sql"))?;
        crate::accounts::phase("oauth_migration_before_commit")?;
        tx.commit()?;
        self.check_initialized()
    }
}
/// Earlier releases ended every grant 30 days after approval, also as a table
/// constraint. SQLite can only change that by rebuilding the table. The rows,
/// their references and the schema version stay, so an older release still
/// reads the file.
fn lift_grant_limit(c: &mut Connection) -> Result<()> {
    let limited: Option<bool> = c.query_row("SELECT instr(sql,'created_at+2592000')>0 FROM sqlite_schema WHERE type='table' AND name='oauth_grants'",
        [], |r| r.get(0)).optional()?;
    if !limited.ok_or_else(unavailable)? { return Ok(()); }
    // Dropping the old table must not cascade into codes, tokens and approvals.
    // SQLite ignores this setting inside a transaction.
    c.pragma_update(None, "foreign_keys", false)?;
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch("
CREATE TABLE oauth_grants_rebuilt (
 id TEXT PRIMARY KEY NOT NULL,
 account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
 generation INTEGER NOT NULL CHECK(generation>0),
 client TEXT NOT NULL,
 resource TEXT NOT NULL,
 write_scope INTEGER NOT NULL CHECK(write_scope IN (0,1)),
 created_at INTEGER NOT NULL,
 expires_at INTEGER NOT NULL,
 revoked INTEGER NOT NULL DEFAULT 0 CHECK(revoked IN (0,1)),
 CHECK(expires_at>created_at)
);
INSERT INTO oauth_grants_rebuilt(id,account_id,generation,client,resource,write_scope,created_at,expires_at,revoked)
 SELECT id,account_id,generation,client,resource,write_scope,created_at,expires_at,revoked FROM oauth_grants ORDER BY rowid;
DROP TABLE oauth_grants;
ALTER TABLE oauth_grants_rebuilt RENAME TO oauth_grants;
CREATE INDEX oauth_grants_account ON oauth_grants(account_id);")?;
    if tx.prepare("PRAGMA foreign_key_check")?.exists([])? { return Err(unavailable()); }
    crate::accounts::phase("oauth_grant_limit_before_commit")?;
    tx.commit()?;
    c.pragma_update(None, "foreign_keys", true)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_grant_table_loses_only_its_limit() {
        let mut c = Connection::open_in_memory().unwrap();
        c.pragma_update(None, "foreign_keys", true).unwrap();
        let old = include_str!("oauth.sql").replace("CHECK(expires_at>created_at)", "CHECK(expires_at>created_at AND expires_at<=created_at+2592000)");
        assert!(old.contains("2592000"));
        c.execute_batch("CREATE TABLE accounts(id TEXT PRIMARY KEY NOT NULL); INSERT INTO accounts VALUES('owner');").unwrap();
        c.execute_batch(&old).unwrap();
        c.execute_batch(include_str!("oauth-management.sql")).unwrap();
        c.execute_batch("INSERT INTO oauth_grants VALUES('one','owner',1,'client','resource',1,100,200,0),('two','owner',2,'client','resource',0,100,300,1);
            INSERT INTO oauth_permissions_v2 VALUES('one');
            INSERT INTO oauth_codes VALUES(zeroblob(32),'owner',1,'{}',150,'one');
            INSERT INTO oauth_tokens VALUES(zeroblob(32),'one','refresh',200,0);").unwrap();
        let dump = |c: &Connection| ["SELECT group_concat(id||account_id||generation||client||resource||write_scope||created_at||expires_at||revoked) FROM oauth_grants",
            "SELECT group_concat(grant_id) FROM oauth_permissions_v2", "SELECT group_concat(grant_id||expires_at) FROM oauth_codes",
            "SELECT group_concat(grant_id||kind||expires_at) FROM oauth_tokens"].map(|sql| c.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap());
        let before = dump(&c);
        assert!(c.execute("UPDATE oauth_grants SET expires_at=2592101 WHERE id='one'", []).is_err());
        lift_grant_limit(&mut c).unwrap();
        assert_eq!(dump(&c), before);
        c.execute("UPDATE oauth_grants SET expires_at=2592101 WHERE id='one'", []).unwrap();
        assert!(c.execute("UPDATE oauth_grants SET expires_at=100 WHERE id='one'", []).is_err());
        // The references still point at the table and still cascade.
        assert!(c.execute("INSERT INTO oauth_permissions_v2 VALUES('absent')", []).is_err());
        lift_grant_limit(&mut c).unwrap();
        c.execute("DELETE FROM accounts", []).unwrap();
        assert_eq!(c.query_row("SELECT (SELECT count(*) FROM oauth_grants)+(SELECT count(*) FROM oauth_tokens)+(SELECT count(*) FROM oauth_permissions_v2)", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        // The rebuilt table is the one a new server creates.
        let sql = |c: &Connection| c.query_row("SELECT sql FROM sqlite_schema WHERE name='oauth_grants'", [], |r| r.get::<_, String>(0)).unwrap().replace('"', "");
        let fresh = Connection::open_in_memory().unwrap();
        fresh.execute_batch(include_str!("oauth.sql")).unwrap();
        assert_eq!(sql(&c), sql(&fresh));
    }
}
