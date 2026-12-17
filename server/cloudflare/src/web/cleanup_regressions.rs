// SPDX-License-Identifier: MIT
use super::tests::{MEMBER, NOW, OWNER, db, error, req};
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
fn collection(n: u32) -> String {
    let mut bytes = [0u8; 32];
    bytes[..4].copy_from_slice(&n.to_le_bytes());
    format!("collection-{}", URL_SAFE_NO_PAD.encode(bytes))
}
#[test]
fn deletion_drains_bounded_batches_without_rescanning_untouched_rows() {
    let mut db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    for n in 1..=97 {
        register_file(&db, MEMBER, &collection(n)).unwrap();
    }
    cleanup::delete(&db, &actor, MEMBER, NOW).unwrap();
    // Count SQLite VM work per acknowledgement, independent of wall-clock
    // timing. Acknowledging the first batch must not scan the 98-row journal
    // again for every file while the final batch has only two rows left.
    let ticks = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let observed = ticks.clone();
    use std::sync::atomic::Ordering::Relaxed;
    db.progress_handler(
        1,
        Some(move || {
            observed.fetch_add(1, Relaxed);
            false
        }),
    )
    .unwrap();
    let mut costs = Vec::new();
    let mut batches = 0;
    while deletion_pending(&db, MEMBER).unwrap() {
        let rows = retirement_batch(&db).unwrap();
        assert!(!rows.is_empty() && rows.len() <= 32);
        let n = rows.len() as u64;
        ticks.store(0, Relaxed);
        for (account, file) in rows {
            acknowledge_retirement(&db, &account, &file).unwrap();
        }
        costs.push(ticks.load(Relaxed) / n);
        finish_deletions(&db).unwrap();
        db.execute_batch("COMMIT; BEGIN").unwrap(); // durable partial progress
        batches += 1;
    }
    assert_eq!(batches, 4);
    assert!(
        costs[0] <= 2 * costs[3],
        "acknowledgement work grew with remaining journal: {costs:?}"
    );
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM web_files WHERE account=?1",
            [MEMBER],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert!(
        db.query_row("SELECT enabled FROM accounts WHERE id=?1", [OWNER], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    );
}
#[test]
fn publication_fence_accepts_disabled_target_but_never_native_authentication() {
    let db = db();
    db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [MEMBER])
        .unwrap();
    let a = crate::service::account(&db, MEMBER).unwrap();
    authority::recheck_publication(&db, &a).unwrap();
    error(authority::recheck(&db, &a), "stale_authority");
    db.execute(
        "UPDATE accounts SET revision=revision+1 WHERE id=?1",
        [MEMBER],
    )
    .unwrap();
    error(authority::recheck_publication(&db, &a), "stale_authority");
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [OWNER])
        .unwrap();
    error(administrator(&db, &actor, NOW), "stale_authority");
}

#[test]
fn ownership_reconciliation_requires_confirmed_physical_absence() {
    let db = db();
    let active = format!("collection-{MEMBER}");
    register_file(&db, MEMBER, &active).unwrap();
    let (gone, expired, fault, saved) =
        (collection(1), collection(2), collection(3), collection(4));
    for name in [&gone, &expired, &fault, &saved] {
        register_file(&db, MEMBER, name).unwrap();
    }
    db.execute(
        "INSERT INTO data_payloads VALUES(?1,?2,3,zeroblob(32))",
        params![MEMBER, saved],
    )
    .unwrap();
    let mut probes = Vec::new();
    cleanup::reconcile_files_with(&db, MEMBER, |name| {
        probes.push(name.to_owned());
        if name == gone {
            Ok(true)
        } else if name == expired {
            Ok(false)
        } else {
            Err(Error::new("storage_unavailable"))
        }
    })
    .unwrap();
    assert!(!probes.contains(&active));
    assert!(!probes.contains(&saved));
    assert_eq!(probes.len(), 3);
    for (name, expected) in [
        (&gone, false),
        (&expired, true),
        (&fault, true),
        (&saved, true),
        (&active, true),
    ] {
        assert_eq!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM web_files WHERE file=?1)",
                [name],
                |r| r.get::<_, bool>(0)
            )
            .unwrap(),
            expected
        );
    }
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    // Remove only the test's recovery reference; no host file backs it.
    db.execute("DELETE FROM data_payloads", []).unwrap();
    cleanup::delete(&db, &actor, MEMBER, NOW).unwrap();
    let queued = pending_retirements(&db).unwrap();
    assert!(!queued.iter().any(|(_, file)| file == &gone));
    for name in [&expired, &fault] {
        assert!(queued.iter().any(|(_, file)| file == name));
    }
}
#[test]
fn startup_validation_checks_corruption_beyond_the_first_batch() {
    let db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    for n in 1..=97 {
        register_file(&db, MEMBER, &collection(n)).unwrap();
    }
    cleanup::delete(&db, &actor, MEMBER, NOW).unwrap();
    db.execute(
        "INSERT INTO web_retirements VALUES('zzz-invalid',?1)",
        [MEMBER],
    )
    .unwrap();
    error(pending_retirements(&db), "storage_unavailable");
    assert_eq!(
        db.query_row("SELECT count(*) FROM web_retirements", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        99
    );
}
