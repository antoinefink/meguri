// SPDX-License-Identifier: MIT
use crate::{codec, credential, media};
use std::io::{Cursor, Write};
fn archive(meta: &[u8], entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.start_file("_meta", options).unwrap();
    zip.write_all(meta).unwrap();
    zip.finish().unwrap().into_inner()
}
#[test]
fn exact_header_integer_and_duplicate_members() {
    #[derive(serde::Deserialize)]
    struct Exact {
        id: i64,
    }
    assert_eq!(
        codec::json::<Exact>(br#"{"id":9223372036854775807}"#)
            .unwrap()
            .id,
        i64::MAX
    );
    assert!(codec::json::<Exact>(br#"{"id":9223372036854775807,"id":1}"#).is_err());
    assert!(codec::json::<Exact>(br#"{"id":1.0}"#).is_err());
    assert!(codec::json::<Exact>(br#"{"id":9223372036854775808}"#).is_err());
    let nested = format!(
        "{{\"id\":{},\"extra\":{}0{}}}",
        1,
        "[".repeat(128),
        "]".repeat(128)
    );
    assert!(codec::json::<Exact>(nested.as_bytes()).is_err());
}
#[test]
fn zstd_limits_truncation_and_window() {
    let data = zstd::encode_all(&vec![1; 1025][..], 1).unwrap();
    let mut sink = Vec::new();
    assert_eq!(
        codec::decode_with_window(&data[..], &mut sink, 1024, 23)
            .unwrap_err()
            .code,
        "request_too_large"
    );
    assert!(sink.len() <= 1024);
    assert!(codec::decode_with_window(&data[..data.len() - 1], &mut Vec::new(), 1025, 23).is_err());
    let mut output = Vec::new();
    codec::decode_with_window(&data[..], &mut output, 1025, 23).unwrap();
    assert_eq!(output, vec![1; 1025]);
}
#[test]
fn media_verified_mapping_and_deletions() {
    let zip = archive(
        br#"[["a.png","0"],["deleted.png",null]]"#,
        &[("0", b"image")],
    );
    let result = media::parse(&mut Cursor::new(zip), 1024, || Ok(Vec::new())).unwrap();
    assert_eq!(result.len(), 2);
    assert_eq!(result[0].1.as_ref().unwrap().sink, b"image");
    assert!(result[1].1.is_none());
}
#[test]
fn archive_adversaries_do_not_publish_any_member() {
    for meta in [
        br#"[["../bad","0"]]"#.as_slice(),
        br#"[["ok","00"]]"#,
        br#"[["ok",null]]"#,
        br#"[["ok","0"],["second","0"]]"#,
        br#"[["ok","0"],["ok","1"]]"#,
        br#"[["ok","0"],["ok",null]]"#,
    ] {
        let zip = archive(meta, &[("0", b"bytes")]);
        assert!(media::parse(&mut Cursor::new(zip), 1024, || Ok(Vec::new())).is_err());
    }
    let good = archive(br#"[["ok","0"]]"#, &[("0", b"payload")]);
    for index in [0, 30 + 1, good.len() - 22, good.len() - 1] {
        let mut bad = good.clone();
        bad[index] ^= 0x5a;
        assert!(
            media::parse(&mut Cursor::new(bad), 1024, || Ok(Vec::new())).is_err(),
            "corruption at {index}"
        );
    }
    for length in [0, 1, 21, good.len() - 1] {
        assert!(media::parse(&mut Cursor::new(&good[..length]), 1024, || Ok(Vec::new())).is_err());
    }
    assert!(media::parse(&mut Cursor::new(good), 6, || Ok(Vec::new())).is_err());
}
#[test]
fn names_and_password_policy() {
    for bad in ["", "..", "a/b", "a\\b", "e\u{301}.png", "a\0b"] {
        assert!(media::name(bad).is_err());
    }
    assert!(media::name("é.png").is_ok());
    assert!(credential::new_password("short").is_err());
    let h = credential::hash_with_salt("synthetic password", &[19; 16]).unwrap();
    assert!(credential::valid_phc_shape(&h));
    assert!(credential::verify("synthetic password", &h));
    assert!(!credential::verify("wrong password", &h));
}
#[test]
fn shared_hardened_validation_preserves_programs_without_running_them() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    crate::authority::harden(&mut db).unwrap();
    db.execute_batch(include_str!("../../src/collection/schema.sql"))
        .unwrap();
    db.execute_batch("INSERT INTO col VALUES(1,1,0,1,18,0,0,0,'','','','','');
        CREATE TABLE receipts(value TEXT);CREATE TRIGGER foreign_trigger AFTER UPDATE ON col BEGIN INSERT INTO receipts VALUES('ran');END;
        CREATE TABLE extra(id INTEGER PRIMARY KEY,value BLOB);INSERT INTO extra VALUES(9223372036854775807,x'00ff');").unwrap();
    crate::collection::validation::validate(&db).unwrap();
    db.execute("UPDATE col SET mod=2 WHERE id=1", []).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM receipts", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT id FROM extra", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        i64::MAX
    );
    db.execute_batch("CREATE TABLE generated(a INTEGER,b INTEGER GENERATED ALWAYS AS(abs(a)))")
        .unwrap();
    assert!(crate::collection::validation::validate(&db).is_err());
}
#[test]
fn durable_clock_floor_never_extends_authority_under_a_backwards_sample() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("authority.sql")).unwrap();
    assert_eq!(
        crate::authority::clock(&c, 1800000000000).unwrap(),
        1800000000000
    );
    assert_eq!(
        crate::authority::clock(&c, 1799999999999).unwrap_err().code,
        "storage_unavailable"
    );
    assert_eq!(
        crate::authority::clock(&c, 1800000000001).unwrap(),
        1800000000001
    );
}
#[test]
fn native_hostkeys_survive_legacy_expiry_and_sweeps_until_revoked() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("authority.sql")).unwrap();
    c.execute(
        "INSERT INTO accounts VALUES('synthetic','synthetic','unused',1,1,1,1,'collection',0,0)",
        [],
    )
    .unwrap();
    use base64::Engine;
    let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([23; 32]);
    let digest = credential::bearer(&key).unwrap();
    // A legacy key whose old deadline is long past is still valid.
    c.execute(
        "INSERT INTO hostkeys VALUES(?1,'synthetic',1,1)",
        [digest.as_slice()],
    )
    .unwrap();
    let future = 1800000000000 + 366 * 86_400_000i64;
    crate::authority::sweep(&c, future).unwrap();
    assert_eq!(
        crate::authority::authenticate(&c, &key, future).unwrap().id,
        "synthetic"
    );
    c.execute("UPDATE accounts SET enabled=0", []).unwrap();
    assert_eq!(
        crate::authority::authenticate(&c, &key, future)
            .err()
            .unwrap()
            .code,
        "authentication_failed"
    );
    c.execute("UPDATE accounts SET enabled=1,generation=2", [])
        .unwrap();
    assert_eq!(
        crate::authority::authenticate(&c, &key, future)
            .err()
            .unwrap()
            .code,
        "authentication_failed"
    );
    c.execute("UPDATE accounts SET generation=1", []).unwrap();
    c.execute("DELETE FROM hostkeys", []).unwrap();
    assert_eq!(
        crate::authority::authenticate(&c, &key, future)
            .err()
            .unwrap()
            .code,
        "authentication_failed"
    );
}

#[test]
fn service_stages_cannot_consume_native_capacity_and_both_have_anonymous_reserves() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("authority.sql")).unwrap();
    for n in 0..12 {
        c.execute(
            "INSERT INTO stages VALUES(?1,?2,1,1,999999,'/api/login')",
            rusqlite::params![
                format!("service-{n}"),
                if n < 6 { None } else { Some("owner") }
            ],
        )
        .unwrap();
    }
    crate::authority::stage_room(&c, true, true).unwrap();
    assert_eq!(
        crate::authority::stage_room(&c, false, false)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    c.execute("DELETE FROM stages WHERE id='service-11'", [])
        .unwrap();
    assert_eq!(
        crate::authority::stage_room(&c, false, true)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    crate::authority::stage_room(&c, false, false).unwrap();
    for n in 0..8 {
        c.execute(
            "INSERT INTO stages VALUES(?1,?2,1,1,999999,?3)",
            rusqlite::params![
                format!("native-{n}"),
                if n < 2 { None } else { Some("owner") },
                if n < 2 {
                    "/sync/hostKey"
                } else {
                    "/msync/begin"
                }
            ],
        )
        .unwrap();
        if n == 1 {
            assert_eq!(
                crate::authority::stage_room(&c, true, true)
                    .unwrap_err()
                    .code,
                "rate_limited"
            );
            crate::authority::stage_room(&c, true, false).unwrap();
        }
    }
    assert_eq!(
        crate::authority::stage_room(&c, true, false)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    crate::authority::stage_room(&c, false, false).unwrap();
    c.execute(
        "INSERT INTO stages VALUES('last','owner',1,1,999999,'/api/status')",
        [],
    )
    .unwrap();
    assert_eq!(
        crate::authority::stage_room(&c, false, false)
            .unwrap_err()
            .code,
        "rate_limited"
    );
}

#[test]
fn trusted_clients_normalize_mapped_ipv4_and_ipv6_networks_before_hashing() {
    use crate::authority::client_key;
    assert_eq!(client_key("192.0.2.1"), client_key("::ffff:c000:201"));
    assert_eq!(
        client_key("2001:db8:1:2::1"),
        client_key("2001:0db8:0001:0002::/64")
    );
    assert_eq!(
        client_key("2001:db8:1:2::1"),
        client_key("2001:db8:1:2:ffff::1")
    );
    assert_ne!(client_key("2001:db8:1:2::1"), client_key("2001:db8:1:3::1"));
    assert_eq!(client_key(""), client_key("invalid"));
    assert_eq!(client_key("192.0.2.01"), client_key("unknown"));
}

#[test]
fn minute_buckets_are_bounded_pruned_and_client_refusals_do_not_spend_the_ceiling() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(include_str!("authority.sql")).unwrap();
    c.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<10000) INSERT INTO buckets SELECT 'fixture-'||i,0,1 FROM n").unwrap();
    assert_eq!(
        crate::authority::bucket(&c, "new", 1000, 60)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    assert_eq!(
        c.query_row("SELECT count(*) FROM buckets", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        10000
    );
    crate::authority::bucket(&c, "new", 60000, 60).unwrap();
    assert_eq!(
        c.query_row("SELECT count(*) FROM buckets", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    for _ in 0..60 {
        crate::authority::client_bucket(&c, "oauth", "192.0.2.1", 60000, 60, 600).unwrap();
    }
    assert_eq!(
        crate::authority::client_bucket(&c, "oauth", "192.0.2.1", 60000, 60, 600)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    crate::authority::client_bucket(&c, "oauth", "192.0.2.2", 60000, 60, 600).unwrap();
    assert_eq!(
        c.query_row(
            "SELECT count FROM buckets WHERE name='oauth:installation'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        61
    );
    for client in 3..=11 {
        let count = if client == 11 { 59 } else { 60 };
        for _ in 0..count {
            crate::authority::client_bucket(
                &c,
                "oauth",
                &format!("192.0.2.{client}"),
                60000,
                60,
                600,
            )
            .unwrap();
        }
    }
    assert_eq!(
        crate::authority::client_bucket(&c, "oauth", "192.0.2.12", 60000, 60, 600)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    assert_eq!(
        c.query_row(
            "SELECT count FROM buckets WHERE name='oauth:installation'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        600
    );
    let key = format!(
        "oauth:client:{}",
        crate::authority::client_key("192.0.2.12")
    );
    assert_eq!(
        c.query_row("SELECT count(*) FROM buckets WHERE name=?1", [key], |r| r
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
}
