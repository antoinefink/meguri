# Flaky Card Window tests and spurious server 503s

Started 2026-12-20 from `4c1191c0ffd69823439d87c172874a0aabdcf7a2` on `fix-flaky-tests`. While Edit Template (#367) was under review, three tests failed intermittently, also on `master`. Antoine asked that flaky tests always be fixed at the root, with no retries.

## Server: background maintenance closed the MCP journal's last connection

- **Seen in:** `tests/session.rs` and `mcp_service/search_tests.rs`, about one CI run in two, as an HTTP 503.
- **Cause:** `httpapi::serve` starts the backup and maintenance sweep at once and repeats it every 300 s. The sweep's `expire_journal` opens a writable connection on `state/mcp-operations.sqlite` and drops it. Nothing else kept that journal open, so the drop was the last WAL close: SQLite locks the file exclusively to checkpoint and remove the WAL, and the next opener recovers it. Every native, MCP and admin request checks the journal fence (`check_account`) with a fresh read-only connection and a zero busy timeout, so a request in that window got `storage_unavailable`. Real clients could hit this too.
- **Fix:**
  - `Journal::initialize` now returns its connection after a read that attaches it to the WAL. `Service::open` parks it in `Metadata` beside the parked metadata connection, so no other close is ever the last one. It is dropped before root ownership is released.
  - The fence waits up to 100 ms when busy: closing any WAL connection briefly marks the file locked, even when it is not the last close. It still fails closed after the wait.
- **Test:** `a_live_service_keeps_the_journal_wal_until_shutdown` drives a real `Service`, fresh and after a clean restart. A maintenance-style connection deletes an expired plan and closes; the WAL must remain and the fence must pass. Dropping the service must remove the WAL. Without the parked connection the test fails.

## Swift: `BrowseCardWindowTests` asserted before the inspector was ready

- **Seen in:** `BrowseCardWindowTests.swift`, from time to time.
- **Causes:**
  - The inspector names a note's card before its fields are open, and admits note actions only afterwards (`noteActionTarget()`). The test waited for the card only, then asserted that the window follows the selection, which needs both.
  - The test kept the default render resolver, which returns no media resolver, so the render fails and a failed card is not followed. Whether the failure landed before the assertion was timing.
  - Two sibling tests opened the window before the inspector was ready in the same way. `notesModeRendersOnceTheInspectorNamesTheCard` and `closingLetsTheCardGoAndSpaceTogglesTheWindow` then asserted at once.
- **Fix:** The three tests now wait for `noteActionTarget() != nil` as the other tests in the file do. The first holds the render with `ResolverHold`, like its no-WebKit siblings. No assertion was weakened and no retry was added.

## Core: two timing-dependent tests that turned `master` red

Antoine asked for `master`'s red CI to be fixed too. The `#367` merge run (`50642982271`) failed in `Linux · server` (`media_recovery::synthetic_media_serial_vs_four_way_throughput_probe`, the same 503) and in core shard 2. The 09:30 scheduled run (`50607880343`) failed in core shard 3.

- **`exclusive::check_database_holding_the_slot_keeps_ready_lets_answers_commit_and_blocks_a_server_waiter_until_release`** (meguri-engine): the waiter measured its wait from its own thread's start, then the test required at least 250 ms. On CI the thread started late and measured 230 ms, although it blocked correctly. The test now records the release instant and requires the waiter to return at or after it, within 5 s. The waiter also signals before it waits, so the 300 ms hold starts with it blocked. This is stricter and independent of thread scheduling.
- **`apkg_rules::a_package_past_a_size_limit_is_refused_at_the_inspect_and_leaves_no_staging`** (meguri-package): the "before" listing held `meguri-derived.db-journal` and the "after" one did not. The host creates the derived store in the background, and a new store keeps a rollback journal until it turns to WAL. The shared `listing` helper now waits for the derived host to be idle (`DerivedHost::wait_idle`) and asserts that it got there, so both listings show only what the test's own steps left.
- **`media_recovery::synthetic_media_serial_vs_four_way_throughput_probe`** (server): four parallel downloads each opened a fresh read-only journal connection. With no connection keeping it open, the journal's WAL index needed recovery, and parallel readers with a zero wait collided. The parked connection keeps the index live, and the fence's bounded wait absorbs the rest.

## Review

Implementer session `s-20261220T151807Z-e6325325`. A read-only investigation agent traced the 503 to the journal close (code-only, no Anki source). Antigravity reviewed the diff. It confirmed the WAL reasoning, the drop order, `Send`/`Sync`, that nothing replaces the journal file while the service runs, and that the parked connection holds no read transaction. It found:

- the `failed` race in the first Swift test (high), fixed;
- the brief lock on a non-last close (medium), fixed with the fence's bounded wait;
- a regression test that bypassed `Service::open` (medium), replaced by the service-level test;
- the two sibling Swift tests (low), fixed.

A second Antigravity pass on the core and Swift test changes confirmed that the release check is race-free and stronger. It also confirmed that `wait_idle` covers the derived store's creation, which happens only at bind, resume or replace and never lazily on a commit, and that no Swift assertion was weakened. Its one low finding, a missing start handshake for the waiter, was fixed.
