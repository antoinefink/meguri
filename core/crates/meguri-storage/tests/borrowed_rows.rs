//! The server's read adapter borrows an existing connection without taking
//! transaction or lifecycle authority. All rows here are synthetic.
use meguri_storage::paging::ReadRows;
use meguri_storage::rows::config::ConfigValue;
use meguri_storage::{StorageError, Table};
use rusqlite::Connection;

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
