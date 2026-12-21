// SPDX-License-Identifier: MIT
use super::*;
use serde_json::json;

#[test]
fn detached_sqlite_handler_marks_optional_reserve_without_interrupting() {
    assert!(!mcp::bulk::sqlite_reserve_low());
    {
        let _clock = mcp::bulk::ScanClock::new();
        let mut c = rusqlite::Connection::open_in_memory().unwrap();
        let progress = Progress::install(&mut c, Arc::new(AtomicBool::new(false))).unwrap();
        progress.instructions.store(mcp::bulk::SQLITE_INSTRUCTIONS - 201_000, Ordering::Relaxed);
        let result = c.query_row("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<1000) SELECT sum(x) FROM n", [], |r|r.get::<_,i64>(0)).unwrap();
        assert_eq!(progress.finish(Ok(result)).unwrap(),500_500);
        assert!(mcp::bulk::sqlite_reserve_low());
        assert_eq!(progress.reason.load(Ordering::Relaxed),0);
    }
    assert!(!mcp::bulk::sqlite_reserve_low());
}

#[test]
fn sqlite_interrupt_and_completion_deadline_report_measured_limits_and_progress() {
    let mut c = rusqlite::Connection::open_in_memory().unwrap();
    let progress = Progress::install(&mut c, Arc::new(AtomicBool::new(false))).unwrap();
    progress.instructions.store(mcp::bulk::SQLITE_INSTRUCTIONS - 1000, Ordering::Relaxed);
    let result = c.query_row("WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<10000) SELECT sum(x) FROM n", [], |r| r.get::<_, i64>(0))
        .map_err(|_| Error::new("result_too_large").with_mcp_progress(17));
    let error = progress.finish(result).unwrap_err();
    assert_eq!(error.mcp_size, Some((mcp::bulk::SQLITE_INSTRUCTIONS, mcp::bulk::SQLITE_INSTRUCTIONS, "sqlite_instructions")));
    assert_eq!(error.mcp_progress, Some(17));

    let expired = Progress { start: Instant::now() - Duration::from_millis(mcp::bulk::SCAN_MILLIS + 1),
        instructions: AtomicU64::new(0), reason: AtomicU8::new(0), cancelled: Arc::new(AtomicBool::new(false)) };
    let error = expired.finish(Ok(())).unwrap_err();
    let (actual, limit, unit) = error.mcp_size.unwrap();
    assert!(actual >= limit);
    assert_eq!((limit, unit), (mcp::bulk::SCAN_MILLIS, "milliseconds"));
    let cancelled = Progress::install(&mut c, Arc::new(AtomicBool::new(true))).unwrap();
    assert_eq!(cancelled.finish(Ok(())).unwrap_err().code, "busy");
}

#[test]
fn only_the_three_explicit_native_scan_modes_detach() {
    for (name, args) in [("audit_cards", json!({})), ("search_notes", json!({"fields":[]})),
        ("search_cards", json!({"output":"table"}))] {
        assert!(mcp::scan::supports(name, &args));
    }
    for (name, args) in [("search_notes", json!({"query":"original"})),
        ("search_cards", json!({"query":"original"})), ("count_cards", json!({"search":""})),
        ("get_cards", json!({"card_ids":["1"]}))] {
        assert!(!mcp::scan::supports(name, &args));
    }
}

// Poll once to establish a real semaphore queue position, without sleeps.
async fn pending<F: std::future::Future>(mut future: std::pin::Pin<&mut F>) {
    std::future::poll_fn(|cx| {
        assert!(future.as_mut().poll(cx).is_pending());
        std::task::Poll::Ready(())
    }).await;
}

#[tokio::test]
async fn capacity_waiters_succeed_in_fifo_order_when_a_slot_frees() {
    let capacity = Arc::new(Semaphore::new(2));
    let one = capacity.clone().acquire_owned().await.unwrap();
    let two = capacity.clone().acquire_owned().await.unwrap();
    let first = acquire_capacity(capacity.clone(), Duration::from_secs(6));
    let second = acquire_capacity(capacity.clone(), Duration::from_secs(6));
    tokio::pin!(first, second);
    pending(first.as_mut()).await;
    pending(second.as_mut()).await;
    drop(one);
    pending(second.as_mut()).await;
    let first = tokio::time::timeout(Duration::from_secs(1), first).await.unwrap().unwrap();
    assert_eq!(capacity.available_permits(), 0);
    drop(first);
    let second = tokio::time::timeout(Duration::from_secs(1), second).await.unwrap().unwrap();
    drop((two, second));
    assert_eq!(capacity.available_permits(), 2);
}

#[tokio::test]
async fn cancelled_and_expired_capacity_waiters_release_their_fifo_positions() {
    let capacity = Arc::new(Semaphore::new(2));
    let held = capacity.clone().acquire_many_owned(2).await.unwrap();
    {
        let cancelled = acquire_capacity(capacity.clone(), Duration::from_secs(6));
        tokio::pin!(cancelled);
        pending(cancelled.as_mut()).await;
        // Drop the actual future while queued, before a slot is available.
    }
    let expired = acquire_capacity(capacity.clone(), Duration::ZERO).await.unwrap_err();
    assert_eq!(expired.code, "busy");
    let next = acquire_capacity(capacity.clone(), Duration::from_secs(6));
    tokio::pin!(next);
    pending(next.as_mut()).await;
    drop(held);
    drop(tokio::time::timeout(Duration::from_secs(1), next).await.unwrap().unwrap());
    assert_eq!(capacity.available_permits(), 2);
    capacity.close();
    assert_eq!(acquire_capacity(capacity, Duration::from_secs(6)).await.unwrap_err().code, "busy");
}

#[cfg(feature = "test-hooks")]
mod guarded {
    use super::*;
    use crate::mcp_transport::{self as transport, Backend as _};
    use meguri_model::proto::{ProtoBlob, notetype::{FieldConfig, NotetypeConfig, TemplateConfig}};
    use sha2::Digest as _;
    use std::collections::BTreeMap;
    use std::future::Future;

    const ORIGIN: &str = "https://scan-generated.example.test";
    struct Fixture { _temp: tempfile::TempDir, service: Arc<Service>, token: String, path: PathBuf }
    impl Fixture {
        async fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let mut root = DataRoot::acquire(&temp.path().join("owner"), true).unwrap();
            root.init().unwrap();
            let setup = std::fs::read_to_string(root.setup_file()).unwrap().trim().to_owned();
            let service = Service::open(root, crate::Config::new(ORIGIN, "127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
            let ip = "127.0.0.1".parse().unwrap();
            service.claim(ip, "setup", setup, "generated.admin", "generated scan password".into()).await.unwrap();
            let (_, session) = service.browser_login(ip, "generated.admin", "generated scan password".into()).await.unwrap();
            let browser = service.browser_authority(&session).await.unwrap();
            let verifier = crypto::random_token().unwrap();
            let challenge = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, sha2::Sha256::digest(verifier.as_bytes()));
            let p: BTreeMap<String, String> = [("response_type", "code".into()), ("client_id", "https://chatgpt.com/oauth/client.json".into()),
                ("redirect_uri", "https://chatgpt.com/connector_platform_oauth_redirect".into()), ("resource", format!("{ORIGIN}/mcp")),
                ("scope", oauth::scopes(false).into()), ("code_challenge_method", "S256".into()), ("code_challenge", challenge)]
                .into_iter().map(|(k, v)| (k.into(), v)).collect();
            let redirect = service.oauth_begin(oauth::Authorization::parse(ORIGIN, &p).unwrap()).await.unwrap();
            let handle = redirect.split_once("#request=").unwrap().1;
            service.oauth_consent_read(browser.clone(), handle).await.unwrap();
            let redirect = service.oauth_consent_decide(browser, handle, "read").await.unwrap();
            let url = url::Url::parse(&redirect).unwrap();
            let code = url.query_pairs().find(|(k, _)| k == "code").unwrap().1.into_owned();
            let p = [("grant_type", "authorization_code".into()), ("client_id", "https://chatgpt.com/oauth/client.json".into()),
                ("code", code), ("code_verifier", verifier), ("resource", format!("{ORIGIN}/mcp"))]
                .into_iter().map(|(k, v)| (k.into(), v)).collect();
            let token = serde_json::to_value(service.oauth_token(p).await.unwrap()).unwrap()["access_token"].as_str().unwrap().to_owned();
            let a = service.mcp_authority(&token, false).await.unwrap();
            let path = service.metadata.owner().collection_path(a.account_id()).unwrap();
            let db = schema::open(&path, true).unwrap();
            db.execute("INSERT INTO notetypes VALUES(10,'Generated',0,0,?1)", [ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
            db.execute("INSERT INTO fields VALUES(10,0,'Front',?1)", [ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();
            let mut template = TemplateConfig::default(); template.q_format = "{{Front}}".into();
            db.execute("INSERT INTO templates VALUES(10,0,'Generated',0,0,?1)", [ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
            db.execute_batch("INSERT INTO notes VALUES(1,'generated',10,0,0,'','original',0,0,0,''); INSERT INTO cards VALUES(1,1,1,0,0,0,0,0,1,0,0,0,0,0,0,0,0,'{}')").unwrap();
            Self { _temp: temp, service, token, path }
        }
    }

    fn isolated(service: Arc<Service>) -> McpService {
        let mut bridge = McpService::new(service);
        bridge.scan_capacity = Some(Arc::new(Semaphore::new(2)));
        bridge
    }

    fn parked(service: Arc<Service>) -> (McpService, tokio::sync::oneshot::Receiver<()>, std::sync::mpsc::SyncSender<()>) {
        let (arrived, arrival) = tokio::sync::oneshot::channel();
        let arrived = std::sync::Mutex::new(Some(arrived));
        let (release, released) = std::sync::mpsc::sync_channel(1);
        let released = std::sync::Mutex::new(released);
        let bridge = isolated(service).with_test_probe(Arc::new(move |boundary| {
            if boundary == TestBoundary::ScanRunning {
                if let Some(arrived) = arrived.lock().unwrap().take() { let _ = arrived.send(()); }
                let _ = released.lock().unwrap().recv_timeout(Duration::from_secs(20));
            }
        }));
        (bridge, arrival, release)
    }

    #[tokio::test]
    async fn compact_capabilities_keep_native_grant_modes_and_required_scopes() {
        let f = Fixture::new().await;
        let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
        let bridge = isolated(f.service.clone());
        let read = |arguments| transport::ToolCall::Read { name: "get_capabilities".into(), arguments };
        let transport::ToolOutput::Read(full) = bridge.dispatch(authority.clone(), read(json!({}))).await.ok().unwrap()
            else { panic!("expected capabilities") };
        let transport::ToolOutput::Read(compact) = bridge.dispatch(authority.clone(), read(json!({"compact":true}))).await.ok().unwrap()
            else { panic!("expected capabilities") };
        let mut expected = full.clone();
        for tool in expected["tools"].as_array_mut().unwrap() { tool.as_object_mut().unwrap().remove("input_schema"); }
        assert_eq!(compact, expected);
        assert_eq!(compact["granted_scopes"], json!(["collection:read"]));
        assert_eq!(compact["modes"]["management"], false);
        assert_eq!(compact["modes"]["preview_media"], false);
        assert!(compact.to_string().len() < full.to_string().len());
        for bad in [json!(null), json!(1), json!("true")] {
            assert!(matches!(bridge.dispatch(authority.clone(), read(json!({"compact":bad}))).await,
                Err(transport::DispatchFailure::Tool(transport::ToolFailure::InvalidInput))));
        }
    }

    #[tokio::test]
    async fn queued_scans_leave_ordinary_reads_free_and_recheck_authority_after_waiting() {
        for revoke in [false, true] {
            let f = Fixture::new().await;
            let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
            let gate = f.service.mcp_publication_barrier(&authority).await.unwrap();
            let bridge = isolated(f.service.clone());
            let capacity = bridge.scan_capacity.clone().unwrap();
            let held = capacity.clone().acquire_many_owned(2).await.unwrap();
            {
                let scan = bridge.scan_read(authority.clone(), "search_notes".into(), json!({"fields":["Front"]}));
                tokio::pin!(scan);
                pending(scan.as_mut()).await;
                assert!(gate.try_enter().is_some(), "capacity waiter owns no publication guard");
                drop(gate.enter_mcp().await);
                // Cancel this probe before unrelated I/O can spend its queue deadline.
            }
            let ordinary = bridge.search_notes(authority.clone(),
                SearchInput { note_id: Some("1".into()), ..Default::default() }).await.unwrap();
            assert_eq!(ordinary.notes[0].fields["Front"], "original");
            let metadata = storage::open(f.service.metadata.owner().database(), false).unwrap();
            // Start the authority probe after ordinary I/O. Only the synchronous
            // revocation occurs between establishing its queue position and release.
            let scan = bridge.scan_read(authority, "search_notes".into(), json!({"fields":["Front"]}));
            tokio::pin!(scan);
            pending(scan.as_mut()).await;
            if revoke { metadata.execute("UPDATE oauth_grants SET revoked=1", []).unwrap(); }
            drop(held);
            let result = tokio::time::timeout(Duration::from_secs(10), scan).await.unwrap();
            if revoke { assert_eq!(result.unwrap_err().code, "invalid_token"); }
            else { assert_eq!(result.unwrap()["matching_count"], 1); }
            assert_eq!(capacity.available_permits(), 2);
        }
    }

    #[tokio::test]
    async fn off_gate_scans_allow_publication_and_reads_fence_changes_and_retain_cancelled_workers() {
        for (name, args) in [("search_notes", json!({"fields":["Front"]})),
            ("search_cards", json!({"output":"table"})), ("audit_cards", json!({"checks":["empty_back"]}))] {
            let f = Fixture::new().await;
            let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
            let gate = f.service.mcp_publication_barrier(&authority).await.unwrap();
            let (bridge, arrived, release) = parked(f.service.clone());
            let original = authority.clone();
            let work = tokio::spawn(async move {
                bridge.dispatch(original, transport::ToolCall::Read { name: name.into(), arguments: args }).await
            });
            tokio::time::timeout(Duration::from_secs(10), arrived).await.unwrap().unwrap();
            let held = tokio::time::timeout(Duration::from_secs(5), gate.enter()).await.unwrap();
            drop(held);
            // Both the MCP FIFO and the files executor are available while the
            // synchronous worker is parked with its real SQLite snapshot.
            let ordinary = McpService::new(f.service.clone()).search_notes(authority, SearchInput { note_id: Some("1".into()), ..Default::default() }).await.unwrap();
            assert_eq!(ordinary.notes[0].fields["Front"], "original");
            release.send(()).unwrap();
            let result = tokio::time::timeout(Duration::from_secs(10), work).await.unwrap().unwrap().ok().unwrap();
            let transport::ToolOutput::Read(value) = result else { panic!("expected read result") };
            assert_eq!(value[if name == "audit_cards" { "examined_count" } else { "matching_count" }], 1, "{name}");
        }

        for boundary in ["mcp_scan_pinned", "mcp_scan_ready"] {
            for mutation in ["revision", "publication", "revoke", "revision_revoke", "publication_revoke"] {
                let f = Fixture::new().await;
                let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
                let pause = f.service.hooks.arm(boundary);
                let root = f.service.metadata.owner();
                let admissions = AtomicU64::new(0);
                let bridge = isolated(f.service.clone()).with_test_probe(Arc::new(move |at| {
                    if at == TestBoundary::Admitted && admissions.fetch_add(1, Ordering::Relaxed) == 1
                        && mutation.ends_with("_revoke") {
                        storage::open(root.database(), false).unwrap().execute("UPDATE oauth_grants SET revoked=1", []).unwrap();
                    }
                }));
                let original = authority.clone();
                let work = tokio::spawn(async move { bridge.scan_read(original, "search_notes".into(), json!({"fields":["Front"]})).await });
                tokio::time::timeout(Duration::from_secs(10), pause.arrived()).await.unwrap();
                let gate = f.service.mcp_publication_barrier(&authority).await.unwrap();
                let guard = tokio::time::timeout(Duration::from_secs(5), gate.enter()).await.unwrap();
                let id = authority.account_id().to_owned();
                f.service.metadata.files(move |root| {
                    let _held = (gate, guard);
                    match mutation {
                        "revision" | "revision_revoke" => { schema::open(&root.collection_path(&id)?, true)?.execute_batch("UPDATE notes SET flds='changed'; UPDATE col SET mod=mod+1")?; }
                        "publication" | "publication_revoke" => {
                            let stage = root.stage_collection(&id)?;
                            schema::create_blank(&stage.path, 123, 456)?;
                            stage.activate()?;
                        }
                        _ => { storage::open(root.database(), false)?.execute("UPDATE oauth_grants SET revoked=1", [])?; }
                    }
                    Ok(())
                }).await.unwrap();
                pause.resume();
                let error = tokio::time::timeout(Duration::from_secs(10), work).await.unwrap().unwrap().unwrap_err();
                assert_eq!(error.code, if mutation.ends_with("revoke") { "invalid_token" } else { "conflict" }, "{boundary}/{mutation}");
            }
        }

        let f = Fixture::new().await;
        let authority = f.service.mcp_authority(&f.token, false).await.unwrap();
        let (bridge, arrived, release) = parked(f.service.clone());
        let capacity = bridge.scan_capacity.clone().unwrap();
        let work = tokio::spawn(async move { bridge.scan_read(authority, "search_notes".into(), json!({"fields":[]})).await });
        tokio::time::timeout(Duration::from_secs(10), arrived).await.unwrap().unwrap();
        work.abort(); assert!(work.await.unwrap_err().is_cancelled());
        let idle = capacity.acquire_many_owned(2); tokio::pin!(idle);
        std::future::poll_fn(|cx| {
            assert!(idle.as_mut().poll(cx).is_pending(), "cancelled worker still owns its permit");
            std::task::Poll::Ready(())
        }).await;
        release.send(()).unwrap();
        drop(tokio::time::timeout(Duration::from_secs(10), idle).await.unwrap().unwrap());
        assert_eq!(schema::open(&f.path, false).unwrap().query_row("SELECT flds FROM notes WHERE id=1", [], |r| r.get::<_, String>(0)).unwrap(), "original");
    }
}
