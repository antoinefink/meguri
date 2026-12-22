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
    // More than the 256 outstanding previews permitted to one grant.
    for i in 0..257 {
        let id = j.insert_plan(&p).unwrap();
        let request = format!("generated-request-{i}");
        let mut op = j.prepare(&p.binding, &id, &request, p.clone()).unwrap();
        assert_eq!(count(&j, "mcp_plans"), 0);
        assert_eq!(j.c.query_row("SELECT coalesce(sum(octet_length(body)),0) FROM mcp_plans", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        j.status(&mut op, "committed").unwrap();
        receipts.push(op);
    }
    assert_eq!(count(&j, "mcp_plan_claims"), 257);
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
    assert_eq!(count(&j, "mcp_operations"), 257);
}

#[test]
fn outstanding_preview_limits_remain_enforced_after_consumption() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let mut p = plan();
    let mut first = None;
    for grant in 0..4 {
        // The global limit still applies across independently capped accounts.
        p.binding.context.account = format!("generated-account-{}", grant / 2);
        p.binding.grant = format!("generated-grant-{grant}");
        for _ in 0..256 {
            let id = j.insert_plan(&p).unwrap();
            if first.is_none() { first = Some((id, p.clone())); }
        }
        assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    }
    p.binding.grant = "fifth-grant".into();
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    let (id, first) = first.unwrap();
    j.prepare(&first.binding, &id, "release-one", first.clone()).unwrap();
    j.insert_plan(&p).unwrap();
    assert_eq!(count(&j, "mcp_plans"), 1024);
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
}

#[test]
fn preview_account_count_cap_spans_grants_and_publications_and_reserves_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let mut p = plan();
    // Seed within one transaction to avoid hundreds of unrelated fsyncs.
    let tx = j.c.unchecked_transaction().unwrap();
    for i in 0..(MAX_ACCOUNT_PLANS - 1) {
        p.binding.grant = format!("generated-grant-{}", i / 256);
        p.binding.context.publication = format!("generated-publication-{i}");
        tx.execute("INSERT INTO mcp_plans VALUES(?1,?2,?3,?4,?5,?6,NULL)",
            params![format!("generated-plan-{i}"),p.binding.context.account,p.binding.grant,
                p.binding.context.publication,p.expires,serde_json::to_string(&p).unwrap()]).unwrap();
    }
    tx.commit().unwrap();
    p.binding.grant = "generated-unused-grant".into();
    p.binding.context.publication = "generated-new-publication".into();
    let last = j.insert_plan(&p).unwrap();
    j.plan(&p.binding, &last).unwrap();
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    assert_eq!(count(&j, "mcp_plans"), MAX_ACCOUNT_PLANS);
    p.binding.context.account = "another-generated-account".into();
    let id = j.insert_plan(&p).unwrap();
    j.plan(&p.binding, &id).unwrap();
    assert_eq!(count(&j, "mcp_plans"), MAX_ACCOUNT_PLANS + 1);
}

#[test]
fn preview_account_byte_cap_counts_utf8_and_backups_and_reserves_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let j = Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let mut p = plan();
    p.arguments = json!({"generated":"é"});
    let body = serde_json::to_string(&p).unwrap();
    let backup = MAX_ACCOUNT_PLAN_BYTES - body.len() as i64;
    j.c.execute("INSERT INTO mcp_plans VALUES('generated-full',?1,?2,?3,?4,?5,zeroblob(?6))",
        params![p.binding.context.account,p.binding.grant,p.binding.context.publication,p.expires,body,backup]).unwrap();
    p.binding.grant = "generated-unused-grant".into();
    p.binding.context.publication = "generated-new-publication".into();
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    assert_eq!(count(&j, "mcp_plans"), 1);
    p.binding.context.account = "another-generated-account".into();
    let id = j.insert_plan(&p).unwrap();
    j.plan(&p.binding, &id).unwrap();
    // At exactly the account byte limit insertion is allowed; one byte over is
    // refused. octet_length must count the two UTF-8 bytes of é.
    p.binding.context.account = "generated-account".into();
    let added_for_owner = serde_json::to_string(&p).unwrap().len() as i64;
    j.c.execute("UPDATE mcp_plans SET backup=zeroblob(?1) WHERE id='generated-full'",
        [backup - added_for_owner + 1]).unwrap();
    assert_eq!(j.insert_plan(&p).err().unwrap().code, "busy");
    j.c.execute("UPDATE mcp_plans SET backup=zeroblob(?1) WHERE id='generated-full'",
        [backup - added_for_owner]).unwrap();
    j.insert_plan(&p).unwrap();
    let bytes: i64 = j.c.query_row("SELECT sum(octet_length(body)+coalesce(length(backup),0)) FROM mcp_plans WHERE account=?1",
        [&p.binding.context.account], |r| r.get(0)).unwrap();
    assert_eq!(bytes, MAX_ACCOUNT_PLAN_BYTES);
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

#[tokio::test]
async fn a_live_service_keeps_the_journal_wal_until_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let owner = dir.path().join("owner");
    let config = || crate::Config::new("https://example.test", "127.0.0.1:0".parse().unwrap()).unwrap();
    let mut root = crate::DataRoot::acquire(&owner, true).unwrap();
    root.init().unwrap();
    let path = root.state().join("mcp-operations.sqlite");
    let wal = path.with_extension("sqlite-wal");
    let service = crate::accounts::Service::open(root, config()).await.unwrap();
    // Maintenance's own connection deletes an expired plan, then closes. The
    // service's parked connection keeps that close from being the last one.
    let mut expired = plan();
    expired.expires = 0;
    let j = Journal::open(&path).unwrap();
    j.insert_plan(&expired).unwrap();
    drop(j);
    drop(Journal::open(&path).unwrap());
    assert!(wal.exists(), "the parked connection keeps the WAL");
    check_account(&path, "generated-account").unwrap();
    drop(service);
    assert!(!wal.exists(), "the service's last close checkpoints and removes it");

    // After a clean shutdown there is no WAL: startup's read attaches the
    // parked connection before any write.
    let service = crate::accounts::Service::open(crate::DataRoot::acquire(&owner, false).unwrap(), config()).await.unwrap();
    let j = Journal::open(&path).unwrap();
    j.insert_plan(&expired).unwrap();
    drop(j);
    drop(Journal::open(&path).unwrap());
    assert!(wal.exists(), "the parked connection keeps the WAL after a restart");
    drop(service);
    assert!(!wal.exists());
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

#[test]
fn response_recovery_guidance_separates_safety_capture_undo_and_independent_backups() {
    use images::{Atom,Change,Layout};
    let undoable=Change {layout:Layout {table:"cards".into(),columns:vec!["id".into(),"flags".into()],keys:vec![0]},
        key:vec![Atom::Integer(1)],before:Some(vec![Atom::Integer(1),Atom::Integer(0)]),after:Some(vec![Atom::Integer(1),Atom::Integer(1)])};
    let mut unsupported=undoable.clone();unsupported.layout.columns[1]="due".into();
    let mut created=undoable.clone();created.before=None;
    for (changes,can_undo) in [(vec![],false),(vec![undoable],true),(vec![unsupported],false),(vec![created],false)] {
        for safety in [false,true] {
            let mut p=plan();p.changes=changes.clone();
            if safety {p.safety=Some(SafetyPoint {point_id:"generated-safety".into(),expires:p.expires});}
            let preview=p.preview("generated-plan").unwrap();
            let changed=!changes.is_empty();
            assert_eq!(preview["safety_capture_required"],false);
            assert_eq!(preview["backup_required"],false);
            assert_eq!(preview["undo_supported"],can_undo);
            assert_eq!(preview["backup_retained"],safety);
            assert_eq!(preview["backup_recovery_required"],changed && !can_undo);
            assert_eq!(preview["recovery_source"],if !changed {"none"}else if can_undo {"undo"}else if safety {"safety_point"}else{"independent_backup"});
            for status in ["prepared","indeterminate","not_committed","committed"] {
                let op=Operation {plan_id:"generated-plan".into(),request_id:"generated-request".into(),plan:p.clone(),
                    operation_id:"generated-operation".into(),created:1_700_000_000,status:status.into(),post_context:None};
                let receipt=op.receipt().unwrap();let undo=status=="committed" && can_undo;
                let needs_recovery=changed && status!="not_committed";
                assert_eq!(receipt["undo_supported"],undo);
                assert_eq!(receipt["undo_expires_at"].is_null(),!undo);
                if undo {assert_eq!(receipt["undo_expires_at"],expires_at(op.created+PLAN_SECONDS).unwrap());}
                assert_eq!(receipt["backup_retained"],safety);
                assert_eq!(receipt["recovery"].is_null(),!safety);
                assert_eq!(receipt["backup_recovery_required"],needs_recovery && !undo);
                assert_eq!(receipt["backup_required"],false);
                assert_eq!(receipt["recovery_source"],if !needs_recovery {"none"}else if undo {"undo"}else if safety {"safety_point"}else{"independent_backup"});
            }
        }
    }
    // Mandatory capture remains required even for an otherwise undoable change,
    // and keeping an independent backup never qualifies destructive apply.
    let mut p=plan();p.action="manage_tags".into();p.arguments=json!({"mode":"remove"});
    p.changes=vec![Change {layout:Layout {table:"notes".into(),columns:vec!["id".into(),"mid".into(),"tags".into()],keys:vec![0]},
        key:vec![Atom::Integer(1)],before:Some(vec![Atom::Integer(1),Atom::Integer(10),Atom::Text(b" generated ".to_vec())]),
        after:Some(vec![Atom::Integer(1),Atom::Integer(10),Atom::Text(vec![])])}];
    let preview=p.preview("generated-plan").unwrap();
    assert_eq!(preview["undo_supported"],true);assert_eq!(preview["safety_capture_required"],true);
    assert_eq!(preview["backup_required"],true);assert_eq!(preview["apply_allowed"],false);
    p.safety=Some(SafetyPoint {point_id:"generated-safety".into(),expires:p.expires});
    let preview=p.preview("generated-plan").unwrap();
    assert_eq!(preview["backup_required"],true);assert_eq!(preview["backup_retained"],true);
    assert_eq!(preview["safety_capture_required"],true);assert_eq!(preview["recovery_source"],"undo");
    p.changes[0].after=None;
    let preview=p.preview("generated-plan").unwrap();
    assert_eq!(preview["undo_supported"],false);assert_eq!(preview["safety_capture_required"],true);
    assert_eq!(preview["backup_required"],true);assert_eq!(preview["recovery_source"],"safety_point");
    p.safety=None;
    let preview=p.preview("generated-plan").unwrap();
    assert_eq!(preview["backup_retained"],false);assert_eq!(preview["apply_allowed"],false);
    assert_eq!(preview["recovery_source"],"independent_backup");
    for safety in [false,true] {
        p.safety=if safety {Some(SafetyPoint {point_id:"generated-safety".into(),expires:p.expires})}else{None};
        for status in ["prepared","indeterminate","not_committed","committed"] {
            let op=Operation {plan_id:"generated-plan".into(),request_id:"generated-request".into(),plan:p.clone(),
                operation_id:"generated-operation".into(),created:1_700_000_000,status:status.into(),post_context:None};
            assert_eq!(op.receipt().unwrap()["backup_required"],true);
        }
    }
}

#[test]
fn legacy_operation_summaries_never_advertise_unavailable_undo_deadlines() {
    let dir=tempfile::tempdir().unwrap();let j=Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let p=plan();let id=j.insert_plan(&p).unwrap();
    let mut op=j.prepare(&p.binding,&id,"generated-legacy-undo",p.clone()).unwrap();
    for status in ["prepared","indeterminate","not_committed","committed"] {
        // prepare() already persisted the initial prepared state.
        if status!="prepared" {j.status(&mut op,status).unwrap();}
        assert_eq!(op.status,status);
        let mut legacy=op.receipt().unwrap();legacy["undo_expires_at"]=json!("generated-false-deadline");
        legacy["undo_supported"]=json!(status!="committed");
        j.c.execute("UPDATE mcp_operations SET summary=?1 WHERE id=?2",params![legacy.to_string(),op.operation_id]).unwrap();
        let summary=j.list(&p.binding,0,1).unwrap().remove(0).1;
        assert!(summary["undo_expires_at"].is_null());assert_eq!(summary["undo_supported"],false);
        let stored:String=j.c.query_row("SELECT summary FROM mcp_operations WHERE id=?1",[&op.operation_id],|r|r.get(0)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&stored).unwrap()["undo_expires_at"],"generated-false-deadline");
    }
}

#[test]
fn legacy_list_recovery_guidance_is_bounded_and_never_rewrites_durable_evidence() {
    let dir=tempfile::tempdir().unwrap();let j=Journal::open(&dir.path().join("journal.sqlite")).unwrap();
    let p=plan();let id=j.insert_plan(&p).unwrap();
    let op=j.prepare(&p.binding,&id,"generated-legacy-recovery",p.clone()).unwrap();
    // New summaries retain exactly the guidance produced by receipt().
    assert_eq!(j.list(&p.binding,0,1).unwrap()[0].1,op.receipt().unwrap());
    // The old receipt envelope, before recovery_source/capture guidance. Effects
    // have numeric aggregate changed counts, unlike organization target booleans
    // and atomic_plan's nested action effects. Unknown shapes stay conservative.
    let effects=[
        (json!({"changed":0,"unchanged":1,"results":[{"card_id":"1","changed":false}]}),true),
        (json!({"changed":0,"unchanged":1,"counts":{"tags_registered":0}}),true),
        (json!({"changed":0,"unchanged":1,"actions":[{"action":"set_card_flags","effects":{"changed":0}}]}),true),
        (json!({"changed":1,"unchanged":0,"counts":{"notes_changed":0,"tags_registered":1}}),false),
        (json!({"counts":{"changed_cards":0},"results":[{"changed":false}]}),false),
        (json!({"changed":false}),false),(json!({"changed":"0"}),false),
        (json!({"changed":{}}),false),(json!({"changed":[]}),false),(Value::Null,false),
    ];
    for status in ["prepared","indeterminate","not_committed","committed"] {
        for (effects,noop) in &effects {
            for undo in [false,true] {for retained in [false,true] {
                let legacy=json!({"operation_id":op.operation_id,"status":status,"action":"generated-old-action",
                    "created_at":expires_at(op.created).unwrap(),"retry_until":expires_at(op.created+RETRY_SECONDS).unwrap(),
                    "effects":effects,"committed":status=="committed","expected_revision":Value::Null,
                    "undo_supported":undo && !*noop,"undo_expires_at":"generated-old-deadline",
                    "backup_retained":retained,"recovery":if retained {json!({"point_id":"generated-safety"})}else{Value::Null},
                    "backup_recovery_required":!undo});
                let raw=legacy.to_string();
                // Listing must use bounded summaries even if the private body
                // cannot be parsed; body and summary must remain byte-identical.
                let body="generated invalid body".to_owned();
                j.c.execute("UPDATE mcp_operations SET summary=?1,status=?2,body=?3 WHERE id=?4",
                    params![raw,status,body,op.operation_id]).unwrap();
                let listed=j.list(&p.binding,0,1).unwrap().remove(0).1;
                let can_undo=status=="committed" && undo && !*noop;
                let source=if status=="not_committed" || *noop {"none"}else if can_undo {"undo"}
                    else if retained {"safety_point"}else{"independent_backup"};
                assert_eq!(listed["recovery_source"],source);
                assert_eq!(listed["backup_recovery_required"],matches!(source,"safety_point"|"independent_backup"));
                assert_eq!(listed["undo_supported"],can_undo);
                assert_eq!(listed["undo_expires_at"].is_null(),!can_undo);
                assert_eq!(listed["backup_retained"],retained);assert_eq!(listed["recovery"],legacy["recovery"]);
                assert_eq!(listed["committed"],match status {"committed"=>json!(true),"not_committed"=>json!(false),_=>Value::Null});
                let stored:(String,String,String)=j.c.query_row("SELECT summary,body,status FROM mcp_operations WHERE id=?1",
                    [&op.operation_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(stored,(raw,body,status.to_owned()));
            }}
        }
    }
    // Missing retention evidence cannot be invented from the absence of a point.
    let unknown=json!({"effects":{},"undo_supported":false});
    j.c.execute("UPDATE mcp_operations SET summary=?1,status='committed'",[unknown.to_string()]).unwrap();
    let listed=j.list(&p.binding,0,1).unwrap().remove(0).1;
    assert!(listed.get("recovery_source").is_none());assert!(listed.get("backup_retained").is_none());
    // Expansion beyond the existing result cap fails even when stored bytes fit.
    let mut large=json!({"effects":{"changed":1},"undo_supported":false,"undo_expires_at":null,
        "committed":true,"backup_retained":false,"padding":""});
    large["padding"]=json!("x".repeat(MAX_RESULT_BYTES-large.to_string().len()));
    let raw=large.to_string();assert_eq!(raw.len(),MAX_RESULT_BYTES);
    j.c.execute("UPDATE mcp_operations SET summary=?1",[&raw]).unwrap();
    assert_eq!(j.list(&p.binding,0,1).err().unwrap().code,"result_too_large");
    let stored:String=j.c.query_row("SELECT summary FROM mcp_operations WHERE id=?1",[&op.operation_id],|r|r.get(0)).unwrap();
    assert_eq!(stored,raw);
}
