// SPDX-License-Identifier: MIT
//! Exercise production daily policy without a host: any attempted live file
//! access fails, making idle validation and accidental history pruning visible.
use super::*;
const DAY: i64 = 86_400_000;

fn state() -> (Connection, Authority) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("schema.sql")).unwrap();
    c.execute_batch(include_str!("../authority.sql")).unwrap();
    crate::web::install(&c).unwrap();
    c.execute(
        "INSERT INTO accounts VALUES('owner','owner','hash',1,1,0,0,'collection-unreadable',0,0)",
        [],
    )
    .unwrap();
    let a = crate::service::account(&c, "owner").unwrap();
    // Both old points are beyond retention. Without today's published point,
    // a failed capture must preserve both (rather than only the newest).
    for (id, created) in [("old", DAY), ("newer", 2 * DAY)] {
        c.execute(
            "INSERT INTO data_points VALUES(?1,'owner',?2,'daily','payload',3)",
            params![id, created],
        )
        .unwrap();
    }
    (c, a)
}
fn points(c: &Connection) -> Vec<(String, i64, String)> {
    c.prepare("SELECT id,created,kind FROM data_points ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
}
#[test]
fn failed_collection_capture_preserves_all_history_on_repeated_sweeps() {
    let (c, a) = state();
    let before = points(&c);
    for now in [800 * DAY, 801 * DAY] {
        assert!(maintain_account(&c, &a, now).is_err());
        assert_eq!(points(&c), before);
    }
}
#[test]
fn failed_media_capture_preserves_history_before_collection_io() {
    let (c, a) = state();
    c.execute(
        "INSERT INTO media_blobs VALUES('owner','blob-unreadable',3,'sha1',zeroblob(32))",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO media_names VALUES('owner','media',1,'blob-unreadable')",
        [],
    )
    .unwrap();
    let before = points(&c);
    assert!(maintain_account(&c, &a, 800 * DAY).is_err());
    assert_eq!(points(&c), before);
}
#[test]
fn published_today_skips_unreadable_live_files_and_allows_retention() {
    let (c, a) = state();
    let now = 800 * DAY;
    c.execute(
        "INSERT INTO data_points VALUES('today','owner',?1,'daily','payload',3)",
        [now],
    )
    .unwrap();
    c.execute(
        "INSERT INTO media_names VALUES('owner','broken-catalog',1,'blob-unreadable')",
        [],
    )
    .unwrap();
    maintain_account(&c, &a, now + 1).unwrap();
    assert_eq!(points(&c), vec![("today".into(), now, "daily".into())]);
    maintain_account(&c, &a, now + 2).unwrap();
    assert_eq!(points(&c).len(), 1);
}
#[test]
fn a_before_restore_point_today_does_not_authorize_pruning() {
    let (c, a) = state();
    let now = 800 * DAY;
    c.execute(
        "INSERT INTO data_points VALUES('safety','owner',?1,'before_restore','payload',3)",
        [now],
    )
    .unwrap();
    let before = points(&c);
    assert!(maintain_account(&c, &a, now + 1).is_err());
    assert_eq!(points(&c), before);
}
