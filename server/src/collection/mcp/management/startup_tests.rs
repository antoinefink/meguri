// SPDX-License-Identifier: MIT
//! Generated private startup journals and collections only.
use super::*;

// Public synthetic PHC from the permanent crypto compatibility fixture.
const PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAECAwQFBgcICQoLDA0ODw$krbozlfmG/YbBoj1y9KHSlgK7HHNhVNfzFmZ8bEcWH4";

fn operation(account: &str, publication: &str) -> journal::Operation {
    journal::Operation {
        plan_id: crypto::random_token().unwrap(), request_id: "generated-request".into(),
        operation_id: crypto::random_token().unwrap(), created: crate::accounts::now(),
        status: "prepared".into(),
        plan: journal::Plan {
            binding: journal::Binding {context: Context {account: account.into(),
                publication: publication.into()}, grant: crypto::random_token().unwrap()},
            action: "generated-no-op".into(), arguments: json!({}),
            expected_revision: "generated-before".into(), post_revision: "generated-before".into(),
            tape: Tape {now: 1_700_000_000_000, random: vec![], positions: vec![]},
            changes: vec![], result: json!({}), expires: crate::accounts::now() + PLAN_SECONDS,
            dependencies: "generated-dependencies".into(), undo: None, safety: None,
        },
    }
}

fn insert(c: &Connection, op: &journal::Operation, status: &str) -> i64 {
    c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        rusqlite::params![op.operation_id, op.plan.binding.context.account, op.plan.binding.grant,
            op.plan.binding.context.publication, op.request_id, op.created,
            serde_json::to_string(op).unwrap(), serde_json::to_string(&op.receipt().unwrap()).unwrap(), status]).unwrap();
    c.last_insert_rowid()
}

#[test]
fn indeterminate_fences_do_not_starve_prepared_startup_reconciliation() {
    let dir = tempfile::tempdir().unwrap();
    let mut root = DataRoot::acquire(&dir.path().join("owner"), true).unwrap();
    root.init().unwrap();
    let account_id = crypto::random_token().unwrap();
    let account = account_id.as_str();
    let mut metadata = Connection::open(root.database()).unwrap();
    let tx = metadata.transaction().unwrap();
    let capability: Vec<u8> = tx.query_row("SELECT capability FROM setup", [], |r| r.get(0)).unwrap();
    tx.execute("INSERT INTO accounts(id,username,role,provisioning_state,enabled,password_phc,password_revision,generation) VALUES(?1,'generated.startup','admin','provisioning',1,?2,1,1)",
        rusqlite::params![account, PHC]).unwrap();
    tx.execute("UPDATE capabilities SET state='provisioning',reserved_id=?2 WHERE hash=?1",
        rusqlite::params![capability, account]).unwrap();
    tx.execute("INSERT INTO provisioning_reservations VALUES(?1,?2,'generated.startup','admin',?3)",
        rusqlite::params![capability, account, crypto::digest(PHC.as_bytes()).as_slice()]).unwrap();
    tx.commit().unwrap();
    root.provision(account, &crate::limits::TempBudget::new(
        std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap())).unwrap();
    let tx = metadata.transaction().unwrap();
    tx.execute("UPDATE accounts SET provisioning_state='ready' WHERE id=?1", [account]).unwrap();
    tx.execute("UPDATE capabilities SET state='consumed' WHERE reserved_id=?1", [account]).unwrap();
    tx.execute("UPDATE setup SET phase='closed'", []).unwrap();
    tx.commit().unwrap();
    let epoch = crate::storage::reset::admitted_epoch(&metadata, account).unwrap();
    drop(metadata);
    root.validate().unwrap();
    let path = root.collection_path(account).unwrap();
    let directory = path.parent().unwrap().file_name().unwrap().to_str().unwrap();
    let journal_path = root.state().join("mcp-operations.sqlite");
    let j = journal::Journal::open(&journal_path).unwrap();
    let c = j.test_connection();
    let mut op = operation(account, &format!("1:{epoch}:{directory}"));
    // Historical fences precede the prepared intent, filling the old scan cap.
    // Insert directly to model retained history beyond current admission caps.
    let tx = c.unchecked_transaction().unwrap();
    for _ in 0..MAX_OPERATIONS {
        let id = crypto::random_token().unwrap();
        tx.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,?4,?1,0,'opaque generated fence','{}','indeterminate')",
            rusqlite::params![id, account, op.plan.binding.grant, op.plan.binding.context.publication]).unwrap();
    }
    tx.commit().unwrap();
    let seq = insert(c, &op, "prepared");
    assert!(journal::check_account(&journal_path, account).is_err());
    reconcile(&root, [7;32]).unwrap();
    // A prepared historical no-op is examined and becomes indeterminate.
    assert_eq!(c.query_row("SELECT status FROM mcp_operations WHERE seq=?1", [seq], |r|r.get::<_, String>(0)).unwrap(), "indeterminate");
    op.status = "indeterminate".into();
    assert_eq!(j.operation(&op.plan.binding, &op.operation_id).unwrap().status, op.status);
    assert_eq!(c.query_row("SELECT count(*) FROM mcp_operations WHERE status='indeterminate'", [], |r|r.get::<_, i64>(0)).unwrap(), (MAX_OPERATIONS + 1) as i64);
    assert_eq!(journal::check_account(&journal_path, account).unwrap_err().code, "storage_unavailable");
}

#[test]
fn startup_reader_requires_prepared_catalogue_and_body_status() {
    let dir = tempfile::tempdir().unwrap();
    let j = journal::Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let c = j.test_connection();
    let account = crypto::random_token().unwrap();
    let mut op = operation(&account, "1:0:generated-publication");
    op.status = "indeterminate".into();
    let seq = insert(c, &op, "indeterminate");
    let mut remaining = MAX_BYTES;
    assert!(read_operation(c, seq, &account, &mut remaining).unwrap().is_none());
    assert_eq!(remaining, MAX_BYTES, "fences must not consume the startup byte budget");
    c.execute("UPDATE mcp_operations SET status='prepared' WHERE seq=?1", [seq]).unwrap();
    assert!(read_operation(c, seq, &account, &mut remaining).unwrap().is_none());
    op.status = "prepared".into();
    c.execute("UPDATE mcp_operations SET body=?2 WHERE seq=?1", rusqlite::params![seq, serde_json::to_string(&op).unwrap()]).unwrap();
    assert!(read_operation(c, seq, &account, &mut remaining).unwrap().is_some());
}
