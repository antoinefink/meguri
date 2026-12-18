// SPDX-License-Identifier: MIT
//! Generated restart fixtures exercise Service::open and native HTTP access.
use super::*;

const PASSWORD: &str = "generated management password";

async fn restart(f: Fixture) -> Fixture {
    let Fixture { _dir, service, browser, token, path } = f;
    drop(service);
    let root = DataRoot::acquire(&_dir.path().join("owner"), false).unwrap();
    let service = Service::open(root,
        crate::Config::new(ORIGIN, "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    Fixture { _dir, service, browser, token, path }
}

fn journal_path(f: &Fixture) -> PathBuf {
    f.service.metadata.owner().state().join("mcp-operations.sqlite")
}

fn store_operation(f: &Fixture, op: &mg::journal::Operation) {
    let c = rusqlite::Connection::open(journal_path(f)).unwrap();
    c.pragma_update(None, "secure_delete", true).unwrap();
    assert_eq!(c.execute("UPDATE mcp_operations SET body=?2,summary=?3,status=?4 WHERE id=?1",
        rusqlite::params![op.operation_id, serde_json::to_string(op).unwrap(),
            serde_json::to_string(&op.receipt().unwrap()).unwrap(), op.status]).unwrap(), 1);
}

async fn pending(f: &Fixture, committed: bool) -> mg::journal::Operation {
    if committed {
        let (_, id) = f.seed_committed_flag_change().await;
        let c = rusqlite::Connection::open(journal_path(f)).unwrap();
        let body: String = c.query_row("SELECT body FROM mcp_operations WHERE id=?1", [&id], |r| r.get(0)).unwrap();
        drop(c);
        let mut op: mg::journal::Operation = serde_json::from_str(&body).unwrap();
        op.status = "prepared".into();
        store_operation(f, &op);
        op
    } else {
        let preview = f.preview("set_card_flags", json!({"card_ids":["1"],"flag":4})).await;
        let a = f.service.mcp_authority(&f.token, false).await.unwrap();
        let directory = f.path.parent().unwrap().file_name().unwrap().to_str().unwrap();
        let binding = Binding { context: Context { account: a.account_id().into(),
            publication: a.publication_context(directory) }, grant: a.grant_id().into() };
        let j = Journal::open(&journal_path(f)).unwrap();
        let id = preview["plan_id"].as_str().unwrap();
        let plan = j.plan(&binding, id).unwrap();
        j.prepare(&binding, id, "generated-before-collection-commit", plan).unwrap()
    }
}

fn status(f: &Fixture, id: &str) -> String {
    rusqlite::Connection::open(journal_path(f)).unwrap()
        .query_row("SELECT status FROM mcp_operations WHERE id=?1", [id], |r| r.get(0)).unwrap()
}

async fn native_meta(f: &Fixture, password: &str, expected: u16) {
    let (_, key) = f.service.native_login("127.0.0.1".parse().unwrap(), "generated.admin", password.into()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = crate::httpapi::router(f.service.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).with_graceful_shutdown(async { let _ = stopped.await; }).await.unwrap();
    });
    let response = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(10)).build().unwrap()
        .post(format!("http://{address}/sync/meta"))
        .header("anki-sync", json!({"v":11,"k":key,"c":"generated-startup","s":""}).to_string())
        .body(zstd::stream::encode_all(br#"{"v":11,"cv":"generated-startup"}"#.as_slice(), 0).unwrap())
        .send().await.unwrap();
    assert_eq!(response.status().as_u16(), expected);
    let bytes = response.bytes().await.unwrap();
    if expected == 200 {
        let value: Value = serde_json::from_slice(&zstd::stream::decode_all(bytes.as_ref()).unwrap()).unwrap();
        assert_eq!(value["cont"], true);
        assert_eq!(value["empty"], false);
    } else {
        assert_eq!(bytes.as_ref(), b"storage_unavailable");
    }
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn restart_proves_both_crash_sides_then_native_sync_works_without_a_management_grant() {
    for committed in [false, true] {
        for rotate in [false, true] {
            let f = Fixture::new(true).await;
            let op = pending(&f, committed).await;
            assert!(mg::journal::check_account(&journal_path(&f), &op.plan.binding.context.account).is_err());
            let password = if rotate { "generated replacement password" } else { PASSWORD };
            if rotate {
                f.service.change_password("127.0.0.1".parse().unwrap(), f.browser.clone(), PASSWORD.into(), password.into()).await.unwrap();
            } else {
                f.service.oauth_revoke(f.browser.clone(), op.plan.binding.grant.clone()).await.unwrap();
            }
            let before = f.state();
            let f = restart(f).await;
            assert_eq!(f.service.metadata.owner().collection_path(&op.plan.binding.context.account).unwrap(), f.path);
            assert_eq!(status(&f, &op.operation_id), if committed { "committed" } else { "not_committed" });
            assert_eq!(f.state(), before, "startup must never apply or compensate collection changes");
            assert_eq!(f.service.metadata.run(|c| Ok(c.query_row(
                "SELECT count(*) FROM oauth_grants g JOIN oauth_management m ON m.grant_id=g.id WHERE g.revoked=0", [], |r| r.get::<_, i64>(0))?)).await.unwrap(), 0);
            // This is the first collection request after restart. No management
            // inspection, consent or tool request has triggered reconciliation.
            native_meta(&f, password, 200).await;
            let (_, session) = f.service.browser_login("127.0.0.1".parse().unwrap(), "generated.admin", password.into()).await.unwrap();
            let browser = f.service.browser_authority(&session).await.unwrap();
            let unmanaged = grant(&f.service, &browser, false).await;
            assert!(matches!(f.call_as(&unmanaged, "get_operation", json!({"operation_id":op.operation_id})).await,
                Err(DispatchFailure::Challenge(_))));
            assert_eq!(f.state(), before);
        }
    }
}

#[tokio::test]
async fn indeterminate_fences_do_not_starve_prepared_startup_reconciliation() {
    // Match the startup scan cap; retained history may exceed admission caps.
    const MAX_OPERATIONS: i64 = 1024;
    let mut f = Fixture::new(true).await;
    let mut op = pending(&f, true).await;
    // Use real account/publication and journal evidence, changing only the
    // historical no-op shape whose final authority cannot be proven.
    op.plan.changes.clear();
    store_operation(&f, &op);
    {
        let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
        c.pragma_update(None, "secure_delete", true).unwrap();
        let tx = c.unchecked_transaction().unwrap();
        for seq in 1..=MAX_OPERATIONS {
            let id = crypto::random_token().unwrap();
            tx.execute("INSERT INTO mcp_operations(seq,id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,?3,?4,?5,?2,0,'opaque generated fence','{}','indeterminate')",
                rusqlite::params![-seq, id, op.plan.binding.context.account,
                    op.plan.binding.grant, op.plan.binding.context.publication]).unwrap();
        }
        tx.commit().unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM mcp_operations WHERE account=?1 AND status='indeterminate' AND seq<(SELECT seq FROM mcp_operations WHERE id=?2)",
            rusqlite::params![op.plan.binding.context.account, op.operation_id],
            |r| r.get::<_, i64>(0)).unwrap(), MAX_OPERATIONS);
    }
    assert_eq!(status(&f, &op.operation_id), "prepared");
    assert!(mg::journal::check_account(&journal_path(&f), &op.plan.binding.context.account).is_err());
    let before = f.state();
    for _ in 0..2 {
        f = restart(f).await;
        // The prepared no-op must be examined despite earlier fences, and its
        // promotion and all account fences must survive another service open.
        assert_eq!(status(&f, &op.operation_id), "indeterminate");
        op.status = "indeterminate".into();
        {
            let j = Journal::open(&journal_path(&f)).unwrap();
            assert_eq!(j.operation(&op.plan.binding, &op.operation_id).unwrap().status, op.status);
            let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
            assert_eq!(c.query_row("SELECT count(*) FROM mcp_operations WHERE status='indeterminate'", [],
                |r| r.get::<_, i64>(0)).unwrap(), MAX_OPERATIONS + 1);
        }
        assert_eq!(mg::journal::check_account(&journal_path(&f), &op.plan.binding.context.account).unwrap_err().code,
            "storage_unavailable");
        assert_eq!(f.state(), before, "startup must never apply or compensate collection changes");
        native_meta(&f, PASSWORD, 503).await;
    }
}

#[tokio::test]
async fn restart_keeps_ambiguous_malformed_and_other_publication_intents_fenced() {
    for kind in ["ambiguous", "invalid-json", "duplicate-member", "invalid-image", "wrong-envelope", "other-publication", "indeterminate", "historical-noop"] {
        let f = Fixture::new(true).await;
        let mut op = pending(&f, true).await;
        match kind {
            "ambiguous" => {
                let c = crate::collection::schema::open(&f.path, true).unwrap();
                c.execute("UPDATE col SET mod=mod+1 WHERE id=1", []).unwrap();
            }
            "invalid-json" => {
                let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
                c.execute("UPDATE mcp_operations SET body='generated opaque invalid JSON' WHERE id=?1", [&op.operation_id]).unwrap();
            }
            "duplicate-member" => {
                let body = serde_json::to_string(&op).unwrap();
                let body = format!("{{\"status\":\"committed\",{}", &body[1..]);
                let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
                c.execute("UPDATE mcp_operations SET body=?2 WHERE id=?1", rusqlite::params![op.operation_id,body]).unwrap();
            }
            "invalid-image" => {
                op.plan.changes[0].layout.keys = vec![usize::MAX];
                // Deliberately do not serialize a receipt from malformed images.
                let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
                c.execute("UPDATE mcp_operations SET body=?2 WHERE id=?1", rusqlite::params![op.operation_id,serde_json::to_string(&op).unwrap()]).unwrap();
            }
            "wrong-envelope" => {
                let mut body = op.clone(); body.operation_id = "generated-wrong-operation".into();
                let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
                c.execute("UPDATE mcp_operations SET body=?2 WHERE id=?1", rusqlite::params![op.operation_id,serde_json::to_string(&body).unwrap()]).unwrap();
            }
            "other-publication" => {
                let (prefix, _) = op.plan.binding.context.publication.rsplit_once(':').unwrap();
                op.plan.binding.context.publication = format!("{prefix}:{}", crypto::random_token().unwrap());
                store_operation(&f, &op);
                let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
                c.execute("UPDATE mcp_operations SET publication=?2 WHERE id=?1", rusqlite::params![op.operation_id,op.plan.binding.context.publication]).unwrap();
            }
            "indeterminate" => { op.status = "indeterminate".into(); store_operation(&f, &op); }
            "historical-noop" => { op.plan.changes.clear(); store_operation(&f, &op); }
            _ => unreachable!(),
        }
        let before = f.state();
        let f = restart(f).await;
        assert_eq!(f.state(), before);
        assert_eq!(status(&f, &op.operation_id), if matches!(kind, "ambiguous" | "indeterminate" | "historical-noop") { "indeterminate" } else { "prepared" });
        assert!(mg::journal::check_account(&journal_path(&f), &op.plan.binding.context.account).is_err());
        native_meta(&f, PASSWORD, 503).await;
    }
}

#[tokio::test]
async fn one_real_accounts_opaque_fence_does_not_prevent_another_accounts_startup_recovery() {
    let f = Fixture::new(true).await;
    let invitation = f.service.invitation(f.browser.clone()).await.unwrap();
    let secret = invitation.url.split_once("#token=").unwrap().1.to_owned();
    let member = f.service.claim("127.0.0.1".parse().unwrap(), "invite", secret,
        "generated.member", "generated member password".into()).await.unwrap();
    let op = pending(&f, true).await;
    {
        let c = rusqlite::Connection::open(journal_path(&f)).unwrap();
        c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,'generated-grant','generated-publication','generated-request',?3,'generated opaque invalid JSON','{}','prepared')",
            rusqlite::params![crypto::random_token().unwrap(), member.id, crate::accounts::now()]).unwrap();
    }
    let before = f.state();
    let f = restart(f).await;
    assert_eq!(status(&f, &op.operation_id), "committed");
    assert!(mg::journal::check_account(&journal_path(&f), &member.id).is_err());
    native_meta(&f, PASSWORD, 200).await;
    assert_eq!(f.state(), before);
}

#[tokio::test]
async fn closed_restore_admission_does_not_reconcile_prepared_operations() {
    let f = Fixture::new(true).await;
    let op = pending(&f, true).await;
    let before = f.state();
    f.service.close_admission().await.unwrap();
    let f = restart(f).await;
    assert!(!f.service.admission_open().await.unwrap());
    assert_eq!(status(&f, &op.operation_id), "prepared");
    assert_eq!(f.state(), before);
}
