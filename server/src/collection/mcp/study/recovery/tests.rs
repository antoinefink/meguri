// SPDX-License-Identifier: MIT
use super::*;

const NOW: i64 = 1_800_000_000_000;
const DAY: i64 = 86_400_000;

fn totals(c: &Connection) -> (i64, i64) {
    c.query_row(
        "SELECT count,bytes FROM study_receipt_totals WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn assert_totals(c: &Connection) {
    let tx = c.unchecked_transaction().unwrap();
    let aggregate: (i64, i64) = tx
        .query_row(
            "SELECT count(*),coalesce(sum(octet_length(body)+octet_length(request)+512),0)
             FROM study_receipts",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(totals(&tx), aggregate);
    let rows = |sql: &str| {
        tx.prepare(sql)
            .unwrap()
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_eq!(
        rows("SELECT account,count,bytes FROM study_receipt_accounts ORDER BY account"),
        rows(
            "SELECT account,count(*),sum(octet_length(body)+octet_length(request)+512)
             FROM study_receipts GROUP BY account ORDER BY account"
        )
    );
    tx.commit().unwrap();
}

fn prepare(j: &Journal, account: &str, id: &str, now: i64) {
    j.prepare(
        account,
        "generation",
        id,
        b"request",
        now,
        vec![],
        json!({"text":"été"}),
    )
    .unwrap();
    assert_totals(&j.0);
}

#[test]
fn prepare_complete_expiry_and_purge_keep_exact_cross_connection_totals() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("study.sqlite");
    let journal = Journal::open(&path).unwrap();
    assert_eq!(totals(&journal.0), (0, 0));
    assert_totals(&journal.0);
    prepare(&journal, "a", "expired", NOW - DAY - 1);
    journal
        .complete("a", "generation", "expired", &json!("é"))
        .unwrap();
    assert_totals(&journal.0);
    // Pending intents never expire, and the 24-hour boundary remains inclusive.
    prepare(&journal, "a", "pending", NOW - DAY - 1);
    prepare(&journal, "b", "boundary", NOW - DAY);
    journal
        .complete("b", "generation", "boundary", &Value::Null)
        .unwrap();
    assert_totals(&journal.0);
    let other = Journal::open(&path).unwrap();
    prepare(&other, "b", "fresh", NOW);
    assert_eq!(totals(&journal.0).0, 3);
    assert!(
        journal
            .replay("a", "generation", "expired", b"request")
            .unwrap()
            .is_none()
    );
    assert!(check(&path, "a").is_err());
    assert_eq!(
        journal.replay("b", "generation", "boundary", b"request").unwrap(),
        Some(Value::Null)
    );
    other
        .complete("b", "generation", "fresh", &json!({"longer":"文".repeat(32)}))
        .unwrap();
    assert_totals(&journal.0);
    other
        .complete("b", "generation", "fresh", &Value::Null)
        .unwrap();
    assert_totals(&journal.0);
    drop(other);
    drop(journal);
    purge(&path, "a").unwrap();
    let journal = Journal::initialize(&path).unwrap();
    assert_eq!(totals(&journal.0).0, 2);
    assert_totals(&journal.0);
    drop(journal);
    purge(&path, "b").unwrap();
    let journal = Journal::open(&path).unwrap();
    assert_eq!(totals(&journal.0), (0, 0));
    assert_totals(&journal.0);
}

#[test]
fn failed_prepare_and_uncommitted_mutations_roll_back_counters_across_restart() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("study.sqlite");
    let journal = Journal::open(&path).unwrap();
    prepare(&journal, "a", "expired", NOW - DAY - 1);
    journal
        .complete("a", "generation", "expired", &Value::Null)
        .unwrap();
    prepare(&journal, "a", "duplicate", NOW - DAY);
    let before = totals(&journal.0);
    // The failed insertion must roll back both expiry and its trigger effects.
    assert!(
        journal
            .prepare("a", "generation", "duplicate", b"request", NOW, vec![], Value::Null)
            .is_err()
    );
    assert_eq!(totals(&journal.0), before);
    assert_totals(&journal.0);
    {
        let writer = Journal::open(&path).unwrap();
        let tx = writer.0.unchecked_transaction().unwrap();
        tx.execute("UPDATE study_receipts SET account='moved',body='文',request=X'010203' WHERE id='duplicate'", []).unwrap();
        tx.execute("DELETE FROM study_receipts WHERE id='expired'", [])
            .unwrap();
        tx.execute(
            "INSERT INTO study_receipts VALUES('new','generation','new',X'00',0,1,'{}')",
            [],
        )
        .unwrap();
        // A separate WAL reader sees neither uncommitted receipts nor totals.
        assert_eq!(totals(&journal.0), before);
        assert_totals(&journal.0);
        // Drop the uncommitted transaction, as on a disconnected writer.
    }
    drop(journal);
    let journal = Journal::initialize(&path).unwrap();
    assert_eq!(totals(&journal.0), before);
    assert_totals(&journal.0);
    // Other external writers also account for an account/request/body change.
    journal.0.execute("UPDATE study_receipts SET account='moved',body='文',request=X'010203' WHERE id='duplicate'", []).unwrap();
    assert_totals(&journal.0);
    journal
        .0
        .execute(
            "DELETE FROM study_receipts WHERE account='a' AND generation='generation'",
            [],
        )
        .unwrap();
    assert_totals(&journal.0);
    assert_eq!(totals(&journal.0), (1, 3 + 3 + 512));
}

#[test]
fn reconciliation_completion_deletion_and_ambiguity_preserve_totals() {
    for flags in [0, 4, 5] {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("study.sqlite");
        let journal = Journal::open(&path).unwrap();
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE cards(id INTEGER PRIMARY KEY,flags INTEGER)")
            .unwrap();
        c.execute("INSERT INTO cards VALUES(101,?1)", [flags])
            .unwrap();
        let change = history::Change {
            layout: history::Layout {
                table: "cards".into(),
                columns: vec!["id".into(), "flags".into()],
                keys: vec![0],
            },
            key: vec![history::Atom::Integer(101)],
            before: Some(vec![history::Atom::Integer(101), history::Atom::Integer(0)]),
            after: Some(vec![history::Atom::Integer(101), history::Atom::Integer(4)]),
        };
        journal
            .prepare(
                "a",
                "generation",
                "answer",
                b"request",
                NOW,
                vec![change],
                json!({"accepted":true}),
            )
            .unwrap();
        assert_totals(&journal.0);
        let before = totals(&journal.0);
        drop(journal);
        let journal = Journal::initialize(&path).unwrap();
        let result = journal.reconcile(&c, "a", "generation");
        assert_eq!(result.is_err(), flags == 5);
        assert_totals(&journal.0);
        match flags {
            0 => assert_eq!(totals(&journal.0), (0, 0)),
            4 => {
                assert_eq!(totals(&journal.0).0, 1);
                assert!(totals(&journal.0).1 < before.1);
                assert_eq!(
                    journal.replay("a", "generation", "answer", b"request").unwrap(),
                    Some(json!({"accepted":true}))
                );
            }
            _ => assert_eq!(totals(&journal.0), before),
        }
        drop(journal);
        assert_totals(&Journal::open(&path).unwrap().0);
    }
}

fn legacy(path: &Path) -> Journal {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    let journal = Journal::connect(path, std::time::Duration::from_millis(100)).unwrap();
    journal.0.execute_batch(
        "CREATE TABLE study_receipts(account TEXT NOT NULL,generation TEXT NOT NULL,id TEXT NOT NULL,request BLOB NOT NULL,created INTEGER NOT NULL,pending INTEGER NOT NULL,body TEXT NOT NULL,PRIMARY KEY(account,generation,id)) WITHOUT ROWID;
         INSERT INTO study_receipts VALUES('a','old','same',X'0001',1,0,'é');
         INSERT INTO study_receipts VALUES('a','generation','same',X'00',2,1,'{}');
         INSERT INTO study_receipts VALUES('b','generation','other',X'',3,0,'文');",
    ).unwrap();
    journal
}

#[test]
fn initialize_backfills_legacy_receipts_once_and_open_keeps_existing_files_untouched() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("study.sqlite");
    drop(legacy(&path));
    let journal = Journal::open(&path).unwrap();
    assert!(
        !journal
            .0
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='study_receipt_totals'")
            .unwrap()
            .exists([])
            .unwrap()
    );
    drop(journal);
    let mut journal = Journal::initialize(&path).unwrap();
    assert_eq!(totals(&journal.0), (3, 3 * 512 + 3 + 7));
    assert_totals(&journal.0);
    // A repeated initialization must not backfill again. Only the bootstrap
    // writes these tables during schema setup; trigger writes remain enabled.
    journal
        .0
        .authorizer(Some(|ctx: rusqlite::hooks::AuthContext<'_>| match ctx.action {
            rusqlite::hooks::AuthAction::Insert { table_name }
                if matches!(table_name, "study_receipt_totals" | "study_receipt_accounts") =>
            {
                rusqlite::hooks::Authorization::Deny
            }
            _ => rusqlite::hooks::Authorization::Allow,
        }))
        .unwrap();
    journal.ensure_schema().unwrap();
    drop(journal);
    let journal = Journal::initialize(&path).unwrap();
    assert_totals(&journal.0);
    assert_eq!(
        journal.replay("a", "replacement", "same", b"request").unwrap_err().code,
        "generation_changed"
    );
    let plan = journal
        .0
        .prepare("EXPLAIN QUERY PLAN SELECT 1 FROM study_receipts WHERE account=?1 AND id=?2 LIMIT 1")
        .unwrap()
        .query_map(params!["a", "same"], |r| r.get::<_, String>(3))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(
        plan.iter().any(|s| s.contains("SEARCH") && s.contains("study_account_id")),
        "{plan:?}"
    );
}

#[test]
fn initialization_repairs_empty_files_and_rolls_back_an_interrupted_upgrade() {
    let t = tempfile::tempdir().unwrap();
    let empty = t.path().join("empty.sqlite");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&empty)
        .unwrap();
    let journal = Journal::initialize(&empty).unwrap();
    assert_totals(&journal.0);
    prepare(&journal, "a", "first", NOW);

    let path = t.path().join("legacy.sqlite");
    let mut journal = legacy(&path);
    journal
        .0
        .authorizer(Some(|ctx: rusqlite::hooks::AuthContext<'_>| match ctx.action {
            rusqlite::hooks::AuthAction::Transaction { operation }
                if !matches!(operation, rusqlite::hooks::TransactionOperation::Begin | rusqlite::hooks::TransactionOperation::Rollback) =>
            {
                rusqlite::hooks::Authorization::Deny
            }
            _ => rusqlite::hooks::Authorization::Allow,
        }))
        .unwrap();
    assert!(journal.ensure_schema().is_err());
    assert_eq!(journal.0.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('study_receipt_totals','study_receipt_accounts','study_account_id','study_receipt_insert','study_receipt_delete','study_receipt_update')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(journal);
    let journal = Journal::initialize(&path).unwrap();
    assert_eq!(totals(&journal.0), (3, 3 * 512 + 3 + 7));
    assert_totals(&journal.0);
    prepare(&journal, "c", "new", NOW);
}

#[test]
fn prepare_uses_point_totals_and_exact_request_bytes_at_the_account_limit() {
    let t = tempfile::tempdir().unwrap();
    let path = t.path().join("study.sqlite");
    let mut journal = Journal::open(&path).unwrap();
    // Enough retained rows that a quota aggregate exceeds the VM instruction
    // budget below. This is a work bound, independent of machine load.
    journal.0.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<2000)
         INSERT INTO study_receipts SELECT 'other','generation',CAST(i AS TEXT),X'00',1800000000000,0,'null' FROM n;",
    ).unwrap();
    journal.0.progress_handler(2000, Some(|| true)).unwrap();
    journal.prepare("a", "generation", "point", b"request", NOW, vec![], Value::Null).unwrap();
    journal.0.progress_handler(0, None::<fn() -> bool>).unwrap();
    assert_totals(&journal.0);
    journal
        .complete("a", "generation", "point", &Value::Null)
        .unwrap();
    let request = vec![1u8; 2048];
    let outcome = json!("é");
    let body = serde_json::to_string(&Intent {
        changes: vec![],
        outcome: outcome.clone(),
    })
    .unwrap();
    let added = i64::try_from(body.len() + request.len() + 512).unwrap();
    let held = 16 * 1024 * 1024 - added - 512;
    journal.0.execute("INSERT INTO study_receipts VALUES('full','generation','held',X'',?1,0,CAST(zeroblob(?2) AS TEXT))", params![NOW, held]).unwrap();
    journal
        .prepare("full", "generation", "fits", &request, NOW, vec![], outcome.clone())
        .unwrap();
    assert_totals(&journal.0);
    assert_eq!(journal.0.query_row("SELECT bytes FROM study_receipt_accounts WHERE account='full'", [], |r| r.get::<_, i64>(0)).unwrap(), 16 * 1024 * 1024);
    let before = totals(&journal.0);
    assert_eq!(
        journal.prepare("full", "generation", "refused", &request, NOW, vec![], outcome).unwrap_err().code,
        "storage_unavailable"
    );
    assert_eq!(totals(&journal.0), before);
    assert_totals(&journal.0);
    journal
        .complete("full", "generation", "fits", &Value::Null)
        .unwrap();
    assert_totals(&journal.0);
    drop(journal);
    assert_totals(&Journal::initialize(&path).unwrap().0);
}
