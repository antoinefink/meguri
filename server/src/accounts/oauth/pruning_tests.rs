// SPDX-License-Identifier: MIT
use super::*;

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.pragma_update(None, "foreign_keys", true).unwrap();
    c.execute_batch(
        "CREATE TABLE accounts(id TEXT PRIMARY KEY NOT NULL);
         INSERT INTO accounts VALUES('owner'),('other');",
    )
    .unwrap();
    c.execute_batch(include_str!("../../storage/oauth.sql"))
        .unwrap();
    c.execute_batch(include_str!("../../storage/oauth-management.sql"))
        .unwrap();
    let t = now();
    for (index, id, account, revoked, expires) in [
        (1u8, "live", "owner", false, t + 3600),
        (2, "revoked", "owner", true, t + 3600),
        (3, "expired", "owner", false, t - 60),
        (4, "other-live", "other", false, t + 3600),
    ] {
        c.execute(
            "INSERT INTO oauth_grants(id,account_id,generation,client,resource,write_scope,created_at,expires_at,revoked)
             VALUES(?1,?2,1,'https://chatgpt.com/oauth/client.json','https://fixture.test/mcp',1,?3,?4,?5)",
            params![id, account, t - 120, expires, revoked],
        )
        .unwrap();
        c.execute("INSERT INTO oauth_management VALUES(?1)", [id])
            .unwrap();
        c.execute("INSERT INTO oauth_preview_media VALUES(?1)", [id]).unwrap();
        c.execute(
            "INSERT INTO oauth_codes(hash,account_id,generation,request,expires_at,grant_id) VALUES(?1,?2,1,'{}',?3,?4)",
            params![[index; 32].as_slice(), account, t + 600, id],
        )
        .unwrap();
        for (kind, hash) in [("access", index + 10), ("refresh", index + 20)] {
            c.execute(
                "INSERT INTO oauth_tokens(hash,grant_id,kind,expires_at,consumed) VALUES(?1,?2,?3,?4,1)",
                params![[hash; 32].as_slice(), id, kind, t + 3600],
            )
            .unwrap();
        }
    }
    c
}

fn rows(c: &Connection, sql: &str) -> Vec<String> {
    c.prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn prune_retires_revoked_approvals_and_preserves_history_and_foreign_keys() {
    let mut c = fixture();
    let tx = c.transaction().unwrap();
    prune(&tx).unwrap();
    prune(&tx).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        rows(&c, "SELECT grant_id FROM oauth_management ORDER BY grant_id"),
        ["live", "other-live"]
    );
    assert_eq!(rows(&c, "SELECT grant_id FROM oauth_preview_media ORDER BY grant_id"), ["live", "other-live"]);
    assert_eq!(
        rows(&c, "SELECT id FROM oauth_grants ORDER BY id"),
        ["live", "other-live", "revoked"]
    );
    assert!(
        c.query_row(
            "SELECT revoked FROM oauth_grants WHERE id='revoked'",
            [],
            |r| r.get::<_, bool>(0),
        )
        .unwrap()
    );
    assert_eq!(
        rows(&c, "SELECT grant_id FROM oauth_codes ORDER BY grant_id"),
        ["live", "other-live", "revoked"]
    );
    assert_eq!(
        rows(&c, "SELECT grant_id || ':' || kind || ':' || consumed FROM oauth_tokens ORDER BY grant_id,kind"),
        [
            "live:access:1",
            "live:refresh:1",
            "other-live:access:1",
            "other-live:refresh:1",
            "revoked:access:1",
            "revoked:refresh:1"
        ]
    );
    assert!(
        !c.prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap()
    );
    assert_eq!(
        c.pragma_query_value(None, "foreign_keys", |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn pruning_approval_retirement_rolls_back_with_the_writer() {
    let mut c = fixture();
    let tx = c.transaction().unwrap();
    prune(&tx).unwrap();
    tx.rollback().unwrap();
    assert_eq!(
        rows(&c, "SELECT grant_id FROM oauth_management ORDER BY grant_id"),
        ["expired", "live", "other-live", "revoked"]
    );
    assert_eq!(rows(&c, "SELECT grant_id FROM oauth_preview_media ORDER BY grant_id"), ["expired", "live", "other-live", "revoked"]);
    assert_eq!(
        c.query_row("SELECT count(*) FROM oauth_codes", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        4
    );
    assert_eq!(
        c.query_row("SELECT count(*) FROM oauth_tokens", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        8
    );
}

#[test]
fn v2_pruning_retires_revoked_and_expired_proof_atomically() {
    let mut c = fixture();
    c.execute("DELETE FROM oauth_management", []).unwrap();
    c.execute("INSERT INTO oauth_permissions_v2 SELECT id FROM oauth_grants", []).unwrap();
    let tx = c.transaction().unwrap();
    prune(&tx).unwrap();
    tx.rollback().unwrap();
    assert_eq!(rows(&c, "SELECT grant_id FROM oauth_permissions_v2 ORDER BY grant_id"), ["expired", "live", "other-live", "revoked"]);
    let tx = c.transaction().unwrap();
    prune(&tx).unwrap();
    prune(&tx).unwrap();
    tx.commit().unwrap();
    assert_eq!(rows(&c, "SELECT grant_id FROM oauth_permissions_v2 ORDER BY grant_id"), ["live", "other-live"]);
    assert_eq!(rows(&c, "SELECT id FROM oauth_grants ORDER BY id"), ["live", "other-live", "revoked"]);
    assert_eq!(c.query_row::<i64,_,_>("SELECT count(*) FROM oauth_tokens WHERE grant_id='revoked'", [], |r|r.get(0)).unwrap(),2);
    assert!(!c.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
}
