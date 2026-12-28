//! The server's read adapter borrows an existing connection without taking
//! transaction or lifecycle authority. All rows here are synthetic.
use meguri_storage::paging::{BorrowedRows, ReadRows};
use meguri_storage::rows::config::ConfigValue;
use meguri_storage::{StorageError, Table};
use rusqlite::Connection;
use std::cell::Cell;

#[derive(Default)]
struct ProgressState {
    calls: Cell<usize>,
    cancel: Cell<bool>,
}

struct CallerProgress<'a> {
    connection: &'a Connection,
    state: Box<ProgressState>,
}

unsafe extern "C" fn caller_progress(context: *mut std::ffi::c_void) -> std::ffi::c_int {
    // SAFETY: CallerProgress keeps the box alive until it removes this hook;
    // SQLite calls it synchronously on the connection's thread.
    let state = unsafe { &*context.cast::<ProgressState>() };
    state.calls.set(state.calls.get() + 1);
    i32::from(state.cancel.get())
}

impl<'a> CallerProgress<'a> {
    fn install(connection: &'a Connection) -> Self {
        let state = Box::<ProgressState>::default();
        // SAFETY: the box has a stable address and outlives the registration.
        unsafe {
            rusqlite::ffi::sqlite3_progress_handler(
                connection.handle(), 1, Some(caller_progress),
                std::ptr::from_ref(state.as_ref()).cast_mut().cast(),
            );
        }
        Self { connection, state }
    }

    fn assert_still_installed(&self) {
        let before = self.state.calls.get();
        let sum: i64 = self.connection.query_row(
            "WITH RECURSIVE r(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM r WHERE x < 200) SELECT sum(x) FROM r",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(sum, 20_100);
        assert!(self.state.calls.get() > before, "the caller's progress hook was removed");
    }
}

impl Drop for CallerProgress<'_> {
    fn drop(&mut self) {
        // SAFETY: all statements have returned, and the box is still alive.
        unsafe {
            rusqlite::ffi::sqlite3_progress_handler(self.connection.handle(), 0, None, std::ptr::null_mut());
        }
    }
}

fn connection() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE config (key TEXT PRIMARY KEY, usn INTEGER, mtime_secs INTEGER, val BLOB);
         INSERT INTO config VALUES ('synthetic', 7, 42, x'74727565');
         PRAGMA trusted_schema = OFF;",
    )
    .unwrap();
    c
}

#[test]
fn reads_use_the_callers_connection_and_leave_hardening_and_transactions_alone() {
    let c = connection();
    c.execute_batch("PRAGMA query_only = ON").unwrap();
    let changes = c.total_changes();
    {
        let rows = meguri_storage::paging::BorrowedRows(&c);
        assert_eq!(rows.row_count(Table::Config).unwrap(), 1);
        let stored = rows.config_entry("synthetic").unwrap().unwrap();
        assert_eq!(stored.entry.usn.0, 7);
        assert_eq!(stored.entry.mtime.0, 42);
        assert_eq!(stored.entry.value, b"true");
        assert!(stored.is_blob);
        assert_eq!(
            rows.config_value("synthetic").unwrap(),
            Some(ConfigValue::Bool(true))
        );
        assert!(rows.config_entry("absent").unwrap().is_none());
    }
    assert!(c.is_autocommit());
    assert_eq!(c.total_changes(), changes);
    for (pragma, expected) in [("query_only", 1), ("trusted_schema", 0)] {
        assert_eq!(
            c.pragma_query_value(None, pragma, |r| r.get::<_, i64>(0)).unwrap(),
            expected
        );
    }
    // Dropping the adapter leaves the original connection usable.
    assert!(c.execute("DELETE FROM config", []).is_err());
}

#[test]
fn reads_see_uncommitted_rows_and_do_not_commit_the_callers_transaction() {
    let mut c = connection();
    let tx = c.transaction().unwrap();
    tx.execute("UPDATE config SET val = x'66616c7365'", []).unwrap();
    {
        let rows = meguri_storage::paging::BorrowedRows(&tx);
        assert_eq!(
            rows.config_value("synthetic").unwrap(),
            Some(ConfigValue::Bool(false))
        );
    }
    assert!(!tx.is_autocommit());
    tx.rollback().unwrap();
    assert_eq!(
        meguri_storage::paging::BorrowedRows(&c).config_value("synthetic").unwrap(),
        Some(ConfigValue::Bool(true))
    );
}

#[test]
fn row_errors_propagate_without_repairing_the_borrowed_database() {
    let c = connection();
    c.execute("UPDATE config SET usn = NULL", []).unwrap();
    let changes = c.total_changes();
    let rows = meguri_storage::paging::BorrowedRows(&c);
    assert!(matches!(rows.config_entry("synthetic"), Err(StorageError::Row(_))));
    assert_eq!(c.total_changes(), changes);
    assert!(c.is_autocommit());
}

#[test]
fn borrowed_visitors_preserve_caller_progress_on_success_and_failed_reads() {
    let c = connection();
    c.execute_batch(
        "CREATE TABLE notes (id INTEGER, mid INTEGER, tags TEXT, flds TEXT);
         INSERT INTO notes VALUES (10, 1, 'synthetic', 'synthetic field');
         CREATE TABLE cards (id INTEGER, nid INTEGER, did INTEGER, odid INTEGER,
                             type INTEGER, queue INTEGER, due INTEGER, odue INTEGER, ivl INTEGER, data TEXT);
         INSERT INTO cards VALUES (20, 10, 1, 0, 0, 0, 1, 0, 0, '{}');
         CREATE TABLE revlog (id INTEGER, cid INTEGER, usn INTEGER, ease INTEGER,
                              ivl INTEGER, lastIvl INTEGER, factor INTEGER, time INTEGER, type INTEGER);
         INSERT INTO revlog VALUES (30, 20, 0, 3, 1, 0, 2500, 100, 0);",
    ).unwrap();
    let progress = CallerProgress::install(&c);
    let rows = BorrowedRows(&c);
    type Read = fn(&BorrowedRows<'_>, &dyn Fn() -> bool) -> Result<(), StorageError>;
    let visitors: [Read; 8] = [
        |r, cancel| r.visit_id_rows("SELECT id FROM notes", &[], cancel, &mut |_| true),
        |r, cancel| r.visit_count_rows("SELECT count(*) FROM notes", &[], cancel, &mut |_| true),
        |r, cancel| r.visit_note_tags(cancel, &mut |_, _, _| true),
        |r, cancel| r.visit_tags_of_notes(&[10], cancel, &mut |_, _| true),
        |r, cancel| r.visit_note_fields(&[1.into()], None, cancel, &mut |_, _, _| true),
        |r, cancel| r.visit_stats_cards(cancel, &mut |_| true),
        |r, cancel| r.visit_stats_revlog(0, None, cancel, &mut |_| true),
        |r, cancel| r.visit_stats_histories(cancel, &mut |_| true),
    ];
    for read in visitors {
        let before = progress.state.calls.get();
        read(&rows, &|| false).unwrap();
        assert!(progress.state.calls.get() > before, "the caller's hook must run during the read");
        progress.assert_still_installed();

        // A caller-owned budget interrupts the borrowed read itself, rather
        // than being displaced by storage's always-false cancel callback.
        progress.state.cancel.set(true);
        let error = read(&rows, &|| false).unwrap_err();
        progress.state.cancel.set(false);
        assert!(matches!(error, StorageError::Sqlite { code: 9, .. }), "{error:?}");
        progress.assert_still_installed();

        assert!(matches!(read(&rows, &|| true), Err(StorageError::Sqlite { code: 9, .. })));
        progress.assert_still_installed();
    }
    rows.visit_stats_revlog(0, Some(31), &|| false, &mut |_| true).unwrap();
    progress.assert_still_installed();
    assert_eq!(rows.config_value("synthetic").unwrap(), Some(ConfigValue::Bool(true)));
    progress.assert_still_installed();
}

#[test]
fn borrowed_prepare_mode_row_and_callback_exits_preserve_caller_progress() {
    let c = connection();
    let progress = CallerProgress::install(&c);
    let rows = BorrowedRows(&c);
    for sql in ["SELECT id FROM missing_table", "SELECT 1, 2, 3", "SELECT 'synthetic'"] {
        assert!(rows.visit_id_rows(sql, &[], &|| false, &mut |_| true).is_err());
        progress.assert_still_installed();
    }
    rows.visit_id_rows("SELECT 1 UNION ALL SELECT 2", &[], &|| false, &mut |_| false).unwrap();
    progress.assert_still_installed();

    let cancelled = Cell::new(false);
    let mut seen = 0;
    let error = rows.visit_id_rows("SELECT 1 UNION ALL SELECT 2", &[], &|| cancelled.get(), &mut |_| {
        seen += 1;
        cancelled.set(true);
        true
    }).unwrap_err();
    assert!(matches!(error, StorageError::Sqlite { code: 9, .. }));
    assert_eq!(seen, 1, "borrowed visitors poll cancellation between rows");
    progress.assert_still_installed();

    c.execute("UPDATE config SET usn = NULL", []).unwrap();
    assert!(matches!(rows.config_entry("synthetic"), Err(StorageError::Row(_))));
    progress.assert_still_installed();
}
