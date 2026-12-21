// SPDX-License-Identifier: MIT
//! Generated private startup journals and collections only.
use super::*;

fn operation(account: &str, publication: &str) -> journal::Operation {
    journal::Operation {
        plan_id: crypto::random_token().unwrap(), request_id: "generated-request".into(),
        operation_id: crypto::random_token().unwrap(), created: crate::accounts::now(),
        status: "prepared".into(), post_context: None,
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
