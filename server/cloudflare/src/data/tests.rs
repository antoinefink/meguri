// SPDX-License-Identifier: MIT
//! Metadata and parsing tests need neither host entropy nor a native filesystem.
use super::*;
fn metadata() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("schema.sql")).unwrap();
    c
}
#[test]
fn account_scoping_and_no_io_history() {
    let c = metadata();
    c.execute(
        "INSERT INTO data_points VALUES('one','alice',1700000000123,'daily','not-opened',123)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO data_points VALUES('two','bob',1700000000999,'daily','not-opened',456)",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO data_point_media VALUES('one','a','blob-shared',3,'abc',X'00')",
        [],
    )
    .unwrap();
    let history = recovery::history(&c, "alice").unwrap();
    let value = serde_json::to_value(&history).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(value[0]["id"], "one");
    assert_eq!(value[0]["created_at"], 1700000000);
    assert_eq!(value[0]["size_bytes"], 123);
    assert!(recovery::history(&c, "nobody").unwrap().is_empty());
    assert!(retained_blob(&c, "alice", "blob-shared").unwrap());
    assert!(!retained_blob(&c, "bob", "blob-shared").unwrap());
    assert!(!retained_blob(&c, "alice", "absent").unwrap());
}
#[test]
fn strict_empty_and_destination_parsing_never_accept_duplicate_credentials() {
    for input in [
        br#"{"extra":true}"#.as_slice(),
        b"null",
        b"[]",
        b"{",
        b"{\"x\":1,\"x\":2}",
    ] {
        assert!(parse::<Empty>(input).is_err());
    }
    assert!(parse::<Empty>(b"{}").is_ok());
    let repeated=br#"{"endpoint":"https://store.invalid","bucket":"a","region":"r","access_key_id":"a","secret_access_key":"one","secret_access_key":"two"}"#;
    assert!(parse::<storage::Destination>(repeated).is_err());
    assert!(parse::<Empty>(&vec![b' '; crate::collection::mcp::MAX_REQUEST_BYTES + 1]).is_err());
}
#[test]
fn backup_storage_is_local_and_contains_no_credentials() {
    let c = metadata();
    let status = storage::backup_status(&c).unwrap();
    assert_eq!(
        status,
        json!({"previous_storage":"disk","deployment":"cloudflare","current_storage":"disk","destination":null,"remaining_local_points":0,"remote_points":0})
    );
}
#[test]
fn exact_p4_seeded_position_vector() {
    use crate::collection::mcp::WriteRuntime;
    assert_eq!(Runtime::new(1).random_position(1).unwrap(), 825);
    assert!(Runtime::new(0).now_millis().is_err());
}

#[test]
fn last_pruned_backup_reference_drops_tracking_while_live_media_survives() {
    let c = metadata();
    c.execute_batch(include_str!("../authority.sql")).unwrap();
    c.execute(
        "INSERT INTO accounts VALUES('owner','owner','hash',1,1,1,1,'current',0,0)",
        [],
    )
    .unwrap();
    // Two points in the same retention bucket; only the older one owns media.
    let now = 100 * 86_400_000i64;
    for (id, created) in [("old", now - 2_000), ("new", now - 1_000)] {
        c.execute(
            "INSERT INTO data_points VALUES(?1,'owner',?2,'daily','payload',3)",
            params![id, created],
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO media_blobs VALUES('owner','live',3,'sha1',x'00')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO media_names VALUES('owner','a',1,'live')", [])
        .unwrap();
    c.execute(
        "INSERT INTO data_media_files VALUES('owner','live',3,'sha1',x'00')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO data_point_media VALUES('old','a','live',3,'sha1',x'00')",
        [],
    )
    .unwrap();
    retention::prune(&c, "owner", now, None).unwrap();
    recovery::cleanup(&c, "owner").unwrap();
    assert!(!retained_blob(&c, "owner", "live").unwrap());
    assert_eq!(
        c.query_row("SELECT count(*) FROM data_media_files", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    // No host file exists in this metadata-only test: attempting to retire the
    // live blob would have failed cleanup above. Its live metadata is preserved.
    assert_eq!(
        c.query_row("SELECT count(*) FROM media_blobs", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    c.execute("UPDATE media_names SET blob='replacement',usn=2", [])
        .unwrap();
    c.execute("DELETE FROM media_blobs WHERE blob='live'", [])
        .unwrap();
    recovery::cleanup(&c, "owner").unwrap();
}
