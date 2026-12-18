// SPDX-License-Identifier: MIT
//! Generated private startup journals and collections only.
use super::*;

fn operation(account: &str, publication: &str) -> journal::Operation {
    journal::Operation {
        plan_id: "generated-plan".into(), request_id: "generated-request".into(),
        operation_id: "generated-operation".into(), created: crate::accounts::now(),
        status: "prepared".into(),
        plan: journal::Plan {
            binding: journal::Binding {context: Context {account: account.into(),
                publication: publication.into()}, grant: "generated-grant".into()},
            action: "generated-no-op".into(), arguments: json!({}),
            expected_revision: "generated-before".into(), post_revision: "generated-before".into(),
            tape: Tape {now: 1_700_000_000_000, random: vec![], positions: vec![]},
            changes: vec![], result: json!({}), expires: crate::accounts::now() + PLAN_SECONDS,
            dependencies: "generated-dependencies".into(), undo: None, safety: None,
        },
    }
}

fn insert(c: &Connection, op: &journal::Operation, status: &str) -> i64 {
    c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,?4,?5,?6,?7,'{}',?8)",
        rusqlite::params![op.operation_id, op.plan.binding.context.account, op.plan.binding.grant,
            op.plan.binding.context.publication, op.request_id, op.created,
            serde_json::to_string(op).unwrap(), status]).unwrap();
    c.last_insert_rowid()
}

#[test]
fn indeterminate_fences_do_not_starve_prepared_startup_reconciliation() {
    let dir = tempfile::tempdir().unwrap();
    let mut root = DataRoot::acquire(&dir.path().join("owner"), true).unwrap();
    root.init().unwrap();
    let account = "generated-startup-account";
    root.provision(account, &crate::limits::TempBudget::new(
        std::num::NonZeroU64::new(128 * 1024 * 1024).unwrap())).unwrap();
    let metadata = Connection::open(root.database()).unwrap();
    metadata.execute("INSERT INTO accounts VALUES(?1,'generated.startup','member','ready',1,'unused-generated-proof',1,1)", [account]).unwrap();
    drop(metadata);
    let path = root.collection_path(account).unwrap();
    let directory = path.parent().unwrap().file_name().unwrap().to_str().unwrap();
    let journal_path = root.state().join("mcp-operations.sqlite");
    let j = journal::Journal::open(&journal_path).unwrap();
    let c = j.test_connection();
    let mut op = operation(account, &format!("1:0:{directory}"));
    // Historical fences precede the prepared intent, filling the old scan cap.
    // Insert directly to model retained history beyond current admission caps.
    let tx = c.unchecked_transaction().unwrap();
    for i in 0..MAX_OPERATIONS {
        let id = format!("generated-fence-{i}");
        tx.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,'generated-grant',?3,?1,0,'opaque generated fence','{}','indeterminate')",
            rusqlite::params![id, account, op.plan.binding.context.publication]).unwrap();
    }
    tx.commit().unwrap();
    let seq = insert(c, &op, "prepared");
    assert!(journal::check_account(&journal_path, account).is_err());
    reconcile(&root, [7;32]).unwrap();
    // A prepared historical no-op is examined and becomes indeterminate.
    assert_eq!(c.query_row("SELECT status FROM mcp_operations WHERE seq=?1", [seq], |r|r.get::<_, String>(0)).unwrap(), "indeterminate");
    op.status = "indeterminate".into();
    assert_eq!(j.operation(&op.plan.binding, &op.operation_id).unwrap().status, op.status);
    assert_eq!(c.query_row("SELECT count(*) FROM mcp_operations WHERE status='indeterminate'", [], |r|r.get::<_, usize>(0)).unwrap(), MAX_OPERATIONS + 1);
    assert_eq!(journal::check_account(&journal_path, account).unwrap_err().code, "storage_unavailable");
}

#[test]
fn startup_reader_requires_prepared_catalogue_and_body_status() {
    let dir = tempfile::tempdir().unwrap();
    let j = journal::Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let c = j.test_connection();
    let mut op = operation("generated-account", "1:0:generated-publication");
    op.status = "indeterminate".into();
    let seq = insert(c, &op, "indeterminate");
    let mut remaining = MAX_BYTES;
    assert!(read_operation(c, seq, "generated-account", &mut remaining).unwrap().is_none());
    assert_eq!(remaining, MAX_BYTES, "fences must not consume the startup byte budget");
    c.execute("UPDATE mcp_operations SET status='prepared' WHERE seq=?1", [seq]).unwrap();
    assert!(read_operation(c, seq, "generated-account", &mut remaining).unwrap().is_none());
    op.status = "prepared".into();
    c.execute("UPDATE mcp_operations SET body=?2 WHERE seq=?1", rusqlite::params![seq, serde_json::to_string(&op).unwrap()]).unwrap();
    assert!(read_operation(c, seq, "generated-account", &mut remaining).unwrap().is_some());
}
