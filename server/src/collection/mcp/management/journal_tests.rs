// SPDX-License-Identifier: MIT
//! Disposable generated journal fixtures; no collection or account user data.
use super::*;

fn binding() -> Binding {
    Binding {
        context: Context {
            account: "generated-account".into(),
            publication: "7:2:generated-publication".into(),
        },
        grant: "generated-grant".into(),
    }
}

fn plan() -> Plan {
    Plan {
        binding: binding(),
        action: "generated-no-op".into(),
        arguments: json!({"card_ids":["9007199254740993"],"flag":0}),
        expected_revision: "generated-before".into(),
        post_revision: "generated-before".into(),
        tape: Tape { now: 1_700_000_000_000, random: vec![], positions: vec![] },
        changes: vec![],
        result: json!({"changed":0,"unchanged":1,"affected":["9007199254740993"],
            "counts":{"cards":1},"losses":[],"readback":{"flags":0}}),
        expires: crate::accounts::now() + PLAN_SECONDS,
        dependencies: "generated-dependencies".into(),
        undo: None,
        safety: None,
    }
}

fn count(j: &Journal, table: &str) -> i64 {
    // Callers supply only literal fixture-owned table names.
    j.c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn consumed_previews_release_quota_and_preserve_replay_and_binding_privacy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let j = Journal::open(&path).unwrap();
    let p = plan();
    let mut receipts = vec![];
    // More than the eight outstanding previews permitted to one grant.
    for i in 0..12 {
        let id = j.insert_plan(&p).unwrap();
        let request = format!("generated-request-{i}");
        let mut op = j.prepare(&p.binding, &id, &request, p.clone()).unwrap();
        assert_eq!(count(&j, "mcp_plans"), 0);
        assert_eq!(j.c.query_row("SELECT coalesce(sum(octet_length(body)),0) FROM mcp_plans", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        j.status(&mut op, "committed").unwrap();
        receipts.push(op);
    }
    assert_eq!(count(&j, "mcp_plan_claims"), 12);
    drop(j);
    let j = Journal::open(&path).unwrap();
    for op in receipts {
        let replay = j.prepare(&p.binding, &op.plan_id, &op.request_id, p.clone()).unwrap();
        assert_eq!(replay.operation_id, op.operation_id);
        assert_eq!(replay.receipt().unwrap(), op.receipt().unwrap());
        assert_eq!(serde_json::to_value(replay.plan).unwrap(), serde_json::to_value(&p).unwrap());
        assert_eq!(j.plan(&p.binding, &op.plan_id).err().unwrap().code, "conflict");
        assert_eq!(j.prepare(&p.binding, &op.plan_id, "different-request", p.clone()).err().unwrap().code, "conflict");
        for variant in 0..3 {
            let mut other = p.binding.clone();
            match variant {
                0 => other.grant = "other-grant".into(),
                1 => other.context.account = "other-account".into(),
                _ => other.context.publication = "other-publication".into(),
            }
            assert_eq!(j.plan(&other, &op.plan_id).err().unwrap().code, "not_found");
            assert_eq!(j.operation(&other, &op.operation_id).err().unwrap().code, "not_found");
            assert!(j.replay(&other, &op.request_id).unwrap().is_none());
            assert!(j.list(&other, 0, 50).unwrap().is_empty());
        }
    }
    assert_eq!(count(&j, "mcp_operations"), 12);
}

#[test]
fn outstanding_preview_limits_remain_enforced_after_consumption() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let mut p = plan();
    let mut first = None;
    for grant in 0..8 {
        p.binding.grant = format!("generated-grant-{grant}");
        for _ in 0..8 {
            let id = j.insert_plan(&p).unwrap();
            if first.is_none() { first = Some((id, p.clone())); }
        }
        assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    }
    p.binding.grant = "ninth-grant".into();
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    let (id, first) = first.unwrap();
    j.prepare(&first.binding, &id, "release-one", first.clone()).unwrap();
    j.insert_plan(&p).unwrap();
    assert_eq!(count(&j, "mcp_plans"), 64);
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
}

#[test]
fn failed_plan_release_rolls_back_both_receipt_and_claim() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let p = plan();
    let id = j.insert_plan(&p).unwrap();
    // Inject a deterministic failure at the final write of the transfer.
    j.c.execute_batch("CREATE TRIGGER generated_release_failure BEFORE DELETE ON mcp_plans BEGIN SELECT RAISE(ABORT,'generated failure'); END;").unwrap();
    assert_eq!(j.prepare(&p.binding, &id, "atomic-transfer", p.clone()).err().unwrap().code, "storage_unavailable");
    assert_eq!(count(&j, "mcp_operations"), 0);
    assert_eq!(count(&j, "mcp_plan_claims"), 0);
    assert_eq!(count(&j, "mcp_plans"), 1);
    assert!(j.replay(&p.binding, "atomic-transfer").unwrap().is_none());
    j.plan(&p.binding, &id).unwrap();
    j.c.execute_batch("DROP TRIGGER generated_release_failure").unwrap();
    j.prepare(&p.binding, &id, "atomic-transfer", p.clone()).unwrap();
    assert_eq!(count(&j, "mcp_operations"), 1);
    assert_eq!(count(&j, "mcp_plan_claims"), 1);
    assert_eq!(count(&j, "mcp_plans"), 0);
}

#[test]
fn expiry_prunes_terminal_receipts_but_retains_unresolved_claims_and_fences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let j = Journal::open(&path).unwrap();
    let p = plan();
    let mut unresolved = vec![];
    for status in ["prepared", "indeterminate", "committed", "not_committed"] {
        let id = j.insert_plan(&p).unwrap();
        let mut op = j.prepare(&p.binding, &id, status, p.clone()).unwrap();
        if status != "prepared" { j.status(&mut op, status).unwrap(); }
        if matches!(status, "prepared" | "indeterminate") { unresolved.push(op); }
    }
    j.c.execute("UPDATE mcp_operations SET created=0", []).unwrap();
    let mut expired = p.clone();
    expired.expires = 0;
    j.insert_plan(&expired).unwrap();
    drop(j);
    Journal::initialize(&path).unwrap();
    let j = Journal::open(&path).unwrap();
    assert_eq!(count(&j, "mcp_plans"), 0);
    assert_eq!(count(&j, "mcp_operations"), 2);
    assert_eq!(count(&j, "mcp_plan_claims"), 2);
    assert_eq!(j.unresolved(&p.binding.context.account).unwrap().len(), 2);
    assert_eq!(check_account(&path, &p.binding.context.account).err().unwrap().code, "storage_unavailable");
    check_account(&path, "unrelated-generated-account").unwrap();
    for op in unresolved {
        assert_eq!(j.replay(&p.binding, &op.request_id).unwrap().unwrap().operation_id, op.operation_id);
        assert_eq!(j.prepare(&p.binding, &op.plan_id, "new-request", p.clone()).err().unwrap().code, "conflict");
    }
}

#[tokio::test]
async fn startup_finishes_interrupted_empty_journal_before_native_authority_checks() {
    let dir = tempfile::tempdir().unwrap();
    let mut root = crate::DataRoot::acquire(&dir.path().join("owner"), true).unwrap();
    root.init().unwrap();
    let path = root.state().join("mcp-operations.sqlite");
    // Crash window: the private inode exists, but no SQLite DDL has run.
    let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert_eq!(check_account(&path, "generated-account").err().unwrap().code, "storage_unavailable");
    let service = crate::accounts::Service::open(root,
        crate::Config::new("https://example.test", "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    service.metadata.run(|c| {
        check_metadata(c, "generated-account")?;
        check_metadata(c, "another-generated-account")
    }).await.unwrap();
    let j = Journal::open(&path).unwrap();
    let p = plan();
    let id = j.insert_plan(&p).unwrap();
    j.prepare(&p.binding, &id, "startup-fence", p.clone()).unwrap();
    assert_eq!(check_account(&path, &p.binding.context.account).err().unwrap().code, "storage_unavailable");
    check_account(&path, "another-generated-account").unwrap();
}

#[test]
fn initialization_rejects_unreleased_layout_without_receipt_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap();
    let c = Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE mcp_operations(seq INTEGER PRIMARY KEY,id TEXT,account TEXT,grant_id TEXT,publication TEXT,request_id TEXT,created INTEGER,body TEXT,summary TEXT);").unwrap();
    drop(c);
    assert_eq!(Journal::initialize(&path).err().unwrap().code, "storage_unavailable");
    let c = Connection::open(&path).unwrap();
    assert!(c.prepare("SELECT status FROM mcp_operations").is_err());
}

#[test]
fn ordinary_open_does_not_parse_or_rewrite_receipt_bodies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let j = Journal::open(&path).unwrap();
    let p = plan();
    let id = j.insert_plan(&p).unwrap();
    let op = j.prepare(&p.binding, &id, "generated-body", p.clone()).unwrap();
    // A malformed private receipt fails on access, never through an unrelated
    // account's journal open or a legacy whole-history JSON extraction.
    j.c.execute("UPDATE mcp_operations SET body='generated invalid JSON'", []).unwrap();
    drop(j);
    Journal::initialize(&path).unwrap();
    let j = Journal::open(&path).unwrap();
    assert_eq!(count(&j, "mcp_plan_claims"), 1);
    assert_eq!(j.operation(&p.binding, &op.operation_id).err().unwrap().code, "unsupported_collection");
    check_account(&path, "another-generated-account").unwrap();
    assert_eq!(check_account(&path, &p.binding.context.account).err().unwrap().code, "storage_unavailable");
}

#[test]
fn pre_safety_plans_and_receipts_default_to_no_recovery() {
    // Old durable bodies must remain readable after adding the optional field;
    // deserialization never invents recovery evidence for those old plans.
    let mut old = serde_json::to_value(plan()).unwrap();
    old.as_object_mut().unwrap().remove("safety");
    let restored: Plan = serde_json::from_value(old.clone()).unwrap();
    assert!(restored.safety.is_none());
    let receipt: Operation = serde_json::from_value(json!({
        "plan_id":"p".repeat(43),"request_id":"generated-old-receipt",
        "plan":old,"operation_id":"o".repeat(43),
        "created":crate::accounts::now(),"status":"committed"
    })).unwrap();
    assert!(receipt.plan.safety.is_none());
    assert_eq!(receipt.receipt().unwrap()["backup_retained"],false);
    assert_eq!(receipt.receipt().unwrap()["recovery"],Value::Null);
}
