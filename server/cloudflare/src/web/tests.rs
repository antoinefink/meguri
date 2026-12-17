// SPDX-License-Identifier: MIT
use super::*;

// Synthetic canonical 32-byte bearer values only; no fixture files or host I/O.
pub(super) const OWNER: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
pub(super) const MEMBER: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
const SESSION: &str = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI";
const CAP: &str = "AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM";
const SITE: &str = "https://worker.test";
pub(super) const NOW: i64 = 1_798_000_000_000;

pub(super) fn db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!("../authority.sql")).unwrap();
    install(&db).unwrap();
    db.execute_batch(include_str!("../data/schema.sql"))
        .unwrap();
    db.execute_batch(include_str!("../oauth/schema.sql"))
        .unwrap();
    db.execute_batch("BEGIN").unwrap();
    db.execute(
        "UPDATE installation SET claimed=1,high_clock=?1 WHERE id=1",
        [NOW],
    )
    .unwrap();
    db.execute("UPDATE web_installation SET origin=?1 WHERE id=1", [SITE])
        .unwrap();
    for (id, name, admin) in [(OWNER, "owner", true), (MEMBER, "member", false)] {
        db.execute(
            "INSERT INTO accounts VALUES(?1,?2,'original-phc',1,1,1,?3,?4,0,0)",
            params![id, name, admin, format!("collection-{id}")],
        )
        .unwrap();
    }
    let digest = credential::bearer(SESSION).unwrap();
    db.execute(
        "INSERT INTO web_sessions VALUES(?1,?2,1,?3,?4,0)",
        params![digest.as_slice(), OWNER, NOW + YEAR, NOW],
    )
    .unwrap();
    db
}
pub(super) fn req(method: &str, path: &str) -> Request {
    Request::new(
        method.into(),
        path.into(),
        String::new(),
        SITE.into(),
        [
            ("origin".into(), SITE.into()),
            ("content-type".into(), "application/json".into()),
            ("cookie".into(), format!("{COOKIE}={SESSION}")),
        ]
        .into_iter()
        .collect(),
    )
}
pub(super) fn error<T>(result: Result<T>, code: &str) {
    match result {
        Err(e) => assert_eq!(e.code, code),
        Ok(_) => panic!("expected {code}"),
    }
}
fn cap(db: &Connection, kind: &str, target: Option<&str>, expires: i64) -> [u8; 32] {
    let digest = credential::bearer(CAP).unwrap();
    db.execute(
        "INSERT INTO web_capabilities VALUES(?1,?2,?3,1,?4,?5,?6,'available')",
        params![
            digest.as_slice(),
            kind,
            OWNER,
            target,
            target.map(|_| 1),
            expires
        ],
    )
    .unwrap();
    digest
}
fn login_proof(db: &Connection) -> Proof {
    Proof {
        at: NOW,
        operation: Operation::Login {
            original: snapshot(db, OWNER).unwrap(),
        },
    }
}

#[test]
fn origin_is_pinned_and_csrf_precedes_account_mutation() {
    let db = db();
    for origin in [
        None,
        Some("null"),
        Some("https://evil.test"),
        Some("https://worker.test, https://worker.test"),
    ] {
        let mut r = req("POST", "/api/logout");
        r.headers.remove("origin");
        if let Some(origin) = origin {
            r.headers.insert("origin".into(), origin.into());
        }
        error(prepare(&db, &r, b"{}", "", NOW), "origin_rejected");
    }
    let mut r = req("GET", "/api/status");
    r.origin = "https://alias.test".into();
    r.headers.insert("host".into(), "worker.test".into());
    error(prepare(&db, &r, b"", "", NOW), "origin_rejected");
    assert!(
        !db.query_row("SELECT revoked FROM web_sessions", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}

#[test]
fn cross_site_authorization_requires_explicit_top_level_navigation() {
    let db = db();
    let mut r = req("GET", "/oauth/authorize");
    r.headers.remove("origin");
    // Nonbrowser clients may omit Fetch Metadata entirely.
    check_request(&db, &r, b"").unwrap();
    r.headers
        .insert("sec-fetch-site".into(), "cross-site".into());
    for (mode, dest) in [
        (None, None),
        (Some("navigate"), None),
        (None, Some("document")),
        (Some("no-cors"), Some("image")),
        (Some("navigate"), Some("iframe")),
    ] {
        r.headers.remove("sec-fetch-mode");
        r.headers.remove("sec-fetch-dest");
        if let Some(mode) = mode {
            r.headers.insert("sec-fetch-mode".into(), mode.into());
        }
        if let Some(dest) = dest {
            r.headers.insert("sec-fetch-dest".into(), dest.into());
        }
        error(check_request(&db, &r, b""), "origin_rejected");
    }
    r.headers.insert("sec-fetch-mode".into(), "navigate".into());
    r.headers.insert("sec-fetch-dest".into(), "document".into());
    check_request(&db, &r, b"").unwrap();
    r.headers
        .insert("origin".into(), "https://evil.test".into());
    error(check_request(&db, &r, b""), "origin_rejected");
    r.headers.remove("origin");
    r.path = "/api/me".into();
    error(check_request(&db, &r, b""), "origin_rejected");
    r.path = "/oauth/authorize".into();
    r.method = "POST".into();
    error(check_request(&db, &r, b""), "origin_rejected");
}

#[test]
fn strict_original_json_and_content_type() {
    error(
        parse::<Login>(br#"{"username":"one","username":"two","password":"secret"}"#),
        "invalid_request",
    );
    error(parse::<Empty>(br#"{"unexpected":1}"#), "invalid_request");
    error(parse::<Empty>(b"[]"), "invalid_request");
    error(parse::<Login>(br#"{"username":"one"}"#), "invalid_request");
    let db = db();
    for content in [
        "text/plain",
        "application/json; charset=latin1",
        "application/json; charset=utf-8; extra=x",
    ] {
        let mut r = req("POST", "/api/logout");
        r.headers.insert("content-type".into(), content.into());
        error(prepare(&db, &r, b"{}", "", NOW), "unsupported_content_type");
    }
    let mut r = req("GET", "/api/me");
    r.query = "account=other".into();
    error(prepare(&db, &r, b"", "", NOW), "invalid_request");
}

#[test]
fn hostkeys_are_not_browser_sessions_and_duplicate_cookies_fail() {
    let db = db();
    let digest = credential::bearer(CAP).unwrap();
    db.execute(
        "INSERT INTO hostkeys VALUES(?1,?2,1,?3)",
        params![digest.as_slice(), OWNER, NOW + YEAR],
    )
    .unwrap();
    let mut r = req("GET", "/api/me");
    r.headers.insert("cookie".into(), format!("{COOKIE}={CAP}"));
    error(authenticate(&db, &r, NOW), "authentication_failed");
    r.headers.insert(
        "cookie".into(),
        format!("{COOKIE}={SESSION}; {COOKIE}={SESSION}"),
    );
    error(authenticate(&db, &r, NOW), "authentication_failed");
}

#[test]
fn post_hash_login_rejects_generation_hash_epoch_disabled_or_expired_work() {
    for sql in [
        "UPDATE accounts SET generation=2",
        "UPDATE accounts SET password='replacement'",
        "UPDATE accounts SET epoch=2",
        "UPDATE accounts SET enabled=0",
    ] {
        let db = db();
        let proof = login_proof(&db);
        db.execute_batch(sql).unwrap();
        error(finish(&db, proof, NOW + 1), "authentication_failed");
        assert_eq!(
            db.query_row("SELECT count(*) FROM web_sessions", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    let db = db();
    error(
        finish(&db, login_proof(&db), NOW + crate::LEASE_MS),
        "stale_authority",
    );
}

#[test]
fn logout_between_password_proof_and_finish_blocks_replacement() {
    let db = db();
    let r = req("POST", "/api/logout");
    let actor = authenticate(&db, &r, NOW).unwrap();
    let proof = Proof {
        at: NOW,
        operation: Operation::Password {
            original: snapshot(&db, OWNER).unwrap(),
            actor,
            password: "new-phc".into(),
        },
    };
    prepare(&db, &r, b"{}", "", NOW).unwrap();
    error(finish(&db, proof, NOW + 1), "stale_authority");
    assert_eq!(
        db.query_row("SELECT password FROM accounts WHERE id=?1", [OWNER], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        "original-phc"
    );
    // Formerly valid cookies are idempotent and do not clear another session.
    let response = auth::logout(&db, &r).unwrap();
    assert_eq!(response.status, 200);
    assert!(response.headers["set-cookie"].ends_with("Max-Age=0"));
}

#[test]
fn expiry_at_finish_and_revoked_issuer_block_reset_without_consuming() {
    for mutation in [
        None,
        Some("UPDATE accounts SET generation=2 WHERE administrator=1"),
        Some("UPDATE accounts SET enabled=0 WHERE administrator=1"),
    ] {
        let db = db();
        let digest = cap(&db, "reset", Some(MEMBER), NOW + 10);
        let proof = Proof {
            at: NOW,
            operation: Operation::Reset {
                capability: digest,
                password: "new-phc".into(),
            },
        };
        if let Some(sql) = mutation {
            db.execute_batch(sql).unwrap();
        }
        let time = if mutation.is_none() {
            NOW + 10
        } else {
            NOW + 1
        };
        error(finish(&db, proof, time), "capability_invalid");
        assert_eq!(
            db.query_row("SELECT state FROM web_capabilities", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "available"
        );
        assert_eq!(
            db.query_row(
                "SELECT generation FROM accounts WHERE id=?1",
                [MEMBER],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }
}

#[test]
fn reset_revokes_hostkeys_sessions_and_issued_capabilities_atomically() {
    let db = db();
    let digest = cap(&db, "reset", Some(MEMBER), NOW + 60_000);
    let secret = credential::bearer(CAP).unwrap();
    db.execute(
        "INSERT INTO hostkeys VALUES(?1,?2,1,?3)",
        params![secret.as_slice(), MEMBER, NOW + YEAR],
    )
    .unwrap();
    db.execute(
        "INSERT INTO web_sessions VALUES(?1,?2,1,?3,?4,0)",
        params![secret.as_slice(), MEMBER, NOW + YEAR, NOW],
    )
    .unwrap();
    let proof = Proof {
        at: NOW,
        operation: Operation::Reset {
            capability: digest,
            password: "new-phc".into(),
        },
    };
    assert_eq!(finish(&db, proof, NOW + 1).unwrap().status, 200);
    assert_eq!(
        db.query_row(
            "SELECT generation FROM accounts WHERE id=?1",
            [MEMBER],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM hostkeys", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert!(
        db.query_row(
            "SELECT revoked FROM web_sessions WHERE account=?1",
            [MEMBER],
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
    error(
        accounts::capability(&db, &digest, "reset", NOW + 2),
        "capability_invalid",
    );
}

#[test]
fn failed_mutation_rolls_back_but_attempt_and_clock_accounting_remains() {
    let db = db();
    attempts(&db, "synthetic", NOW).unwrap();
    let result: Result<()> = mutations(&db, || {
        db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [MEMBER])?;
        Err(Error::new("storage_unavailable"))
    });
    error(result, "storage_unavailable");
    assert!(
        db.query_row("SELECT enabled FROM accounts WHERE id=?1", [MEMBER], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM web_attempts", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    error(authority::clock(&db, NOW - 1000), "storage_unavailable");
}

#[test]
fn session_renewal_is_daily_legacy_aware_and_exclusive_at_expiry() {
    let db = db();
    let r = req("GET", "/api/me");
    let before = auth::me(&db, &r, NOW + DAY - 1).unwrap();
    assert!(before.headers["set-cookie"].contains(SESSION));
    assert_eq!(
        db.query_row("SELECT expires FROM web_sessions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        NOW + YEAR
    );
    auth::me(&db, &r, NOW + DAY).unwrap();
    assert_eq!(
        db.query_row("SELECT expires FROM web_sessions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        NOW + DAY + YEAR
    );
    error(
        authenticate(&db, &r, NOW + DAY + YEAR),
        "authentication_failed",
    );
    db.execute(
        "UPDATE web_sessions SET expires=?1,renewed=?2",
        params![NOW + DAY, NOW],
    )
    .unwrap();
    auth::me(&db, &r, NOW).unwrap();
    assert_eq!(
        db.query_row("SELECT expires FROM web_sessions", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        NOW + YEAR
    );
}

#[test]
fn data_epoch_preserves_browser_session_but_fences_pending_publication() {
    let db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    db.execute("UPDATE accounts SET epoch=epoch+1 WHERE id=?1", [OWNER])
        .unwrap();
    recheck(&db, &actor, NOW).unwrap();
    error(recheck_data(&db, &actor, NOW), "stale_authority");
    let mut request = req("POST", "/api/me/browse/page");
    request
        .headers
        .insert("x-meguri-expected-account".into(), MEMBER.into());
    error(
        authorize(&db, &request, b"{}", NOW, false, true),
        "stale_authority",
    );
}

#[test]
fn member_admin_denial_and_sole_admin_protection() {
    let db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    error(
        accounts::disable(&db, &actor, OWNER, NOW),
        "sole_administrator",
    );
    error(
        cleanup::delete(&db, &actor, OWNER, NOW),
        "permission_denied",
    );
    db.execute("UPDATE web_sessions SET account=?1", [MEMBER])
        .unwrap();
    let member = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    error(administrator(&db, &member, NOW), "permission_denied");
}

#[test]
fn deletion_journal_is_account_scoped_durable_and_safe_for_shared_media() {
    let db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    let blob = format!("blob-{CAP}");
    db.execute(
        "INSERT INTO media_blobs VALUES(?1,?2,1,'sha1',x'00')",
        params![MEMBER, blob],
    )
    .unwrap();
    register_file(&db, MEMBER, &format!("collection-{CAP}")).unwrap();
    cleanup::delete(&db, &actor, MEMBER, NOW).unwrap();
    let pending = pending_retirements(&db).unwrap();
    assert_eq!(pending.len(), 3); // active collection, historical collection, media
    assert!(pending.iter().all(|(id, _)| id == MEMBER));
    assert!(pending.iter().any(|(_, file)| file == &blob));
    assert_eq!(
        db.query_row("SELECT count(*) FROM accounts WHERE id=?1", [MEMBER], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.execute_batch("COMMIT; BEGIN").unwrap();
    assert_eq!(pending_retirements(&db).unwrap(), pending);
    db.execute("UPDATE installation SET closed=1", []).unwrap();
    assert!(pending_retirements(&db).unwrap().is_empty());
    error(
        acknowledge_retirement(&db, MEMBER, &blob),
        "admission_closed",
    );
    db.execute("UPDATE installation SET closed=0", []).unwrap();
    for (account, file) in pending {
        acknowledge_retirement(&db, &account, &file).unwrap();
    }
    finish_deletions(&db).unwrap();
    error(cleanup::delete(&db, &actor, MEMBER, NOW), "route_not_found");
    assert!(
        db.query_row("SELECT enabled FROM accounts WHERE id=?1", [OWNER], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    );
}

#[test]
fn corrupt_journal_never_returns_a_partial_cleanup_list() {
    let db = db();
    db.execute("INSERT INTO web_deletions VALUES(?1)", [MEMBER])
        .unwrap();
    db.execute(
        "INSERT INTO web_retirements VALUES('metadata',?1)",
        [MEMBER],
    )
    .unwrap();
    error(pending_retirements(&db), "storage_unavailable");
    db.execute("UPDATE installation SET closed=1", []).unwrap();
    error(pending_retirements(&db), "storage_unavailable");
}

#[test]
fn recovery_retains_data_and_closed_admission_and_checks_original_hash() {
    let db = db();
    let original = snapshot(&db, OWNER).unwrap();
    db.execute("UPDATE installation SET closed=1", []).unwrap();
    db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [OWNER])
        .unwrap();
    let proof = Proof {
        at: NOW,
        operation: Operation::Recovery {
            original,
            password: "recovered-phc".into(),
            reenable: true,
        },
    };
    finish(&db, proof, NOW + 1).unwrap();
    assert!(
        db.query_row("SELECT closed FROM installation", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
    assert_eq!(
        db.query_row("SELECT current FROM accounts WHERE id=?1", [OWNER], |r| {
            r.get::<_, String>(0)
        })
        .unwrap(),
        format!("collection-{OWNER}")
    );
    assert!(
        db.query_row("SELECT enabled FROM accounts WHERE id=?1", [OWNER], |r| {
            r.get::<_, bool>(0)
        })
        .unwrap()
    );
}

#[test]
fn rolling_attempts_persist_and_refuse_until_window_expires() {
    let db = db();
    for n in 0..10 {
        attempts(&db, "same", NOW + n).unwrap();
    }
    error(attempts(&db, "same", NOW + 10), "rate_limited");
    db.execute_batch("COMMIT; BEGIN").unwrap();
    error(attempts(&db, "same", NOW + 11), "rate_limited");
    attempts(&db, "same", NOW + 300_000).unwrap();
}

#[test]
fn setup_rotation_invalidates_pending_proof_before_provisioning() {
    let db = db();
    db.execute("UPDATE installation SET claimed=0", []).unwrap();
    configure_setup(&db, CAP).unwrap();
    let proof = Proof {
        at: NOW,
        operation: Operation::Claim {
            site: SITE.into(),
            kind: "setup",
            capability: credential::bearer(CAP).unwrap(),
            username: "new-owner".into(),
            password: "prepared-phc".into(),
        },
    };
    configure_setup(&db, SESSION).unwrap();
    error(finish(&db, proof, NOW + 1), "capability_invalid");
    assert!(
        !db.query_row("SELECT claimed FROM installation", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}

#[test]
fn backward_clock_cannot_revive_expired_browser_authority() {
    let db = db();
    db.execute("UPDATE web_sessions SET expires=?1", [NOW + 10])
        .unwrap();
    authority::clock(&db, NOW + 10).unwrap();
    error(
        authenticate(&db, &req("GET", "/api/me"), NOW),
        "authentication_failed",
    );
}

#[test]
fn claimed_without_origin_closes_admission() {
    let db = db();
    db.execute("UPDATE web_installation SET origin=NULL", [])
        .unwrap();
    error(
        check_request(&db, &req("GET", "/api/me"), b""),
        "admission_closed",
    );
}
#[test]
fn disabled_target_cannot_receive_or_redeem_a_reset_even_without_generation_change() {
    let db = db();
    let digest = cap(&db, "reset", Some(MEMBER), NOW + 60_000);
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    db.execute("UPDATE accounts SET enabled=0 WHERE id=?1", [MEMBER])
        .unwrap();
    error(
        accounts::capability(&db, &digest, "reset", NOW),
        "capability_invalid",
    );
    error(
        accounts::link(&db, &actor, Some(MEMBER), NOW),
        "route_not_found",
    );
}
#[test]
fn password_proof_keeps_credential_fence_when_only_data_epoch_changes() {
    let db = db();
    let actor = authenticate(&db, &req("POST", "/api/password"), NOW).unwrap();
    let original = snapshot(&db, OWNER).unwrap();
    let proof = Proof {
        at: NOW,
        operation: Operation::Password {
            original,
            actor,
            password: "replacement-phc".into(),
        },
    };
    db.execute("UPDATE accounts SET epoch=epoch+1 WHERE id=?1", [OWNER])
        .unwrap();
    assert_eq!(finish(&db, proof, NOW + 1).unwrap().status, 200);
    assert_eq!(
        db.query_row(
            "SELECT generation FROM accounts WHERE id=?1",
            [OWNER],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert!(
        db.query_row("SELECT revoked FROM web_sessions", [], |r| r
            .get::<_, bool>(0))
            .unwrap()
    );
}
#[test]
fn media_name_without_blob_catalog_is_still_deleted_and_cross_account_checked() {
    let db = db();
    let actor = authenticate(&db, &req("GET", "/api/me"), NOW).unwrap();
    let blob = format!("blob-{CAP}");
    db.execute(
        "INSERT INTO media_names VALUES(?1,'only-name',1,?2)",
        params![MEMBER, blob],
    )
    .unwrap();
    db.execute(
        "INSERT INTO media_names VALUES(?1,'foreign',1,?2)",
        params![OWNER, blob],
    )
    .unwrap();
    error(
        cleanup::delete(&db, &actor, MEMBER, NOW),
        "storage_unavailable",
    );
    db.execute("DELETE FROM media_names WHERE account=?1", [OWNER])
        .unwrap();
    cleanup::delete(&db, &actor, MEMBER, NOW).unwrap();
    assert!(
        pending_retirements(&db)
            .unwrap()
            .iter()
            .any(|(id, file)| id == MEMBER && file == &blob)
    );
}

#[test]
fn closed_status_and_password_attempts_do_not_bypass_admission() {
    let db = db();
    db.execute("UPDATE installation SET closed=1", []).unwrap();
    error(
        prepare(&db, &req("GET", "/api/status"), b"", "", NOW),
        "admission_closed",
    );
    error(
        prepare_admitted(&db, &req("GET", "/api/status"), b"", "", NOW),
        "admission_closed",
    );
    let before: i64 = db
        .query_row("SELECT count(*) FROM web_attempts", [], |r| r.get(0))
        .unwrap();
    for _ in 0..24 {
        error(
            admission(
                &db,
                &req("POST", "/api/login"),
                br#"{"username":"owner","password":"unused"}"#,
                NOW,
            ),
            "admission_closed",
        );
    }
    assert_eq!(
        db.query_row("SELECT count(*) FROM web_attempts", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        before
    );
    db.execute("UPDATE installation SET closed=0", []).unwrap();
    assert!(
        admission(
            &db,
            &req("POST", "/api/login"),
            br#"{"username":"owner","password":"unused"}"#,
            NOW
        )
        .is_ok()
    );
}
