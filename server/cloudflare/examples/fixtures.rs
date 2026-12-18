// SPDX-License-Identifier: MIT
//! Owned synthetic workerd fixtures. Called only by the Docker MG test job.
use rusqlite::{Connection, OpenFlags, params};
use std::{fs, path::Path};
fn fixture(path: &Path, variant: &str) -> Result<(), Box<dyn std::error::Error>> {
    let c = Connection::open(path)?;
    meguri_sync_cloudflare::collection::unicase::register(&c)?;
    c.execute_batch(include_str!("../../src/collection/schema.sql"))?;
    if variant == "oauth" {
        return oauth_fixture(&c);
    }
    c.execute(
        "INSERT INTO col VALUES(1,1800000000,0,1800000000000,18,0,0,0,'','','','','')",
        [],
    )?;
    c.execute_batch("CREATE TABLE foreign_opaque(id INTEGER PRIMARY KEY,payload BLOB,exact TEXT);
        INSERT INTO foreign_opaque VALUES(9223372036854775807,x'0001feff','{\"id\":9223372036854775807,\"negative\":-9223372036854775808}');
        INSERT INTO config VALUES('foreign-exact',0,1,x'39323233333732303336383534373735383037');")?;
    if variant.starts_with("review-") {
        // Same native ix_* USN indexes as Meguri's ddl18.sql. A single real
        // row per table plus ANALYZE reproduces tiny-table planner choices.
        c.execute_batch("UPDATE col SET usn=1;
            INSERT INTO notetypes VALUES(10,'Synthetic type',1800000000,0,x'');
            INSERT INTO fields VALUES(10,0,'Prompt',x'');
            INSERT INTO templates VALUES(10,0,'Synthetic template',1800000000,0,x'');
            INSERT INTO notes VALUES(100,'synthetic-guid',10,1800000000,0,'','synthetic front','synthetic front',0,0,'');
            INSERT INTO cards VALUES(200,100,1,0,1800000000,0,2,2,1,1,2500,1,0,0,0,0,0,'{}');
            INSERT INTO revlog VALUES(1800000000000,200,0,3,1,0,2500,100,1);
            ANALYZE;")?;
        if variant == "review-analyzed" {
            // Prove this fixture exercises the former rejection, rather than
            // merely another successful round on an empty unanalyzed schema.
            let mut scanned = false;
            for table in ["notes", "cards", "revlog"] {
                for predicate in ["usn>=0", "id>0 ORDER BY id LIMIT 1"] {
                    let mut q = c.prepare(&format!(
                        "EXPLAIN QUERY PLAN SELECT id FROM main.{table} WHERE {predicate}"
                    ))?;
                    let plans = q
                        .query_map([], |r| r.get::<_, String>(3))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    scanned |= !plans.iter().any(|p| p.starts_with("SEARCH "));
                }
            }
            assert!(
                scanned,
                "analyzed review fixture must reproduce the old snapshot plan rejection"
            );
        }
        if variant == "review-renamed" {
            c.execute_batch(
                "DROP INDEX ix_cards_usn;
                CREATE INDEX ix_cards_usn ON cards(nid,usn);
                CREATE INDEX \"synthetic \"\"cards\"\"; --\" ON cards(usn);
                ANALYZE;",
            )?;
        } else if let Some(table) = variant.strip_prefix("review-missing-") {
            assert!(["notes", "cards", "revlog"].contains(&table));
            c.execute_batch(&format!("DROP INDEX ix_{table}_usn"))?;
        } else if variant == "review-unsuitable" {
            c.execute_batch(
                "DROP INDEX ix_cards_usn;
                CREATE INDEX ix_cards_usn ON cards(nid,usn);
                CREATE INDEX wrong_collation ON cards(usn COLLATE NOCASE);",
            )?;
        } else if variant == "review-hostile-stats" {
            // Sparse outgoing set: a bogus high estimate must not induce a
            // whole-table snapshot or per-row lookup through a foreign index.
            c.execute_batch("WITH RECURSIVE n(id) AS (VALUES(201) UNION ALL SELECT id+1 FROM n WHERE id<4296)
                INSERT INTO cards SELECT id,100,1,0,1800000000,0,2,2,1,1,2500,1,0,0,0,0,0,'{}' FROM n;
                ANALYZE;
                UPDATE sqlite_stat1 SET stat='1000000000 1000000000' WHERE tbl IN ('notes','cards','revlog');
                ANALYZE sqlite_schema;")?;
        }
    } else if variant == "programs" {
        c.execute_batch("CREATE TABLE trigger_receipts(value TEXT);
            CREATE TRIGGER untrusted_stamp AFTER UPDATE ON col BEGIN INSERT INTO trigger_receipts VALUES('executed'); END;
            CREATE VIEW foreign_view AS SELECT randomblob(1024);")?;
    } else if variant == "expression" {
        c.execute_batch("CREATE INDEX unsafe_expression ON cards(abs(id))")?;
    } else if variant == "generated" {
        c.execute_batch("CREATE TABLE unsafe_generated(id INTEGER,derived INTEGER GENERATED ALWAYS AS(abs(id)))")?;
    } else if variant == "large" {
        // Bounded 6 MiB fixture proves multi-block streaming with opaque bytes.
        for id in 0..96 {
            let mut state = (id + 1) as u64;
            let mut data = vec![0u8; 65536];
            // Deterministic high-entropy fixture, never an entropy source.
            for byte in &mut data {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *byte = state as u8;
            }
            c.execute(
                "INSERT INTO foreign_opaque VALUES(?1,?2,'synthetic')",
                params![id, data],
            )?;
        }
    }
    drop(c);
    Ok(())
}
// Node's SQLite binding cannot register Meguri's unicase collation. Generate
// this collection here instead of changing its DDL to ASCII-only NOCASE: the
// MCP inspections verify the actual index collation before using live names.
fn oauth_fixture(c: &Connection) -> Result<(), Box<dyn std::error::Error>> {
    use meguri_model::proto::{ProtoBlob, notetype::TemplateConfig};

    c.execute_batch(
        "INSERT INTO col VALUES(1,1700000000,1700000000000,1700000000000,18,0,0,0,'','','','','');
        INSERT INTO decks VALUES(1,'Fixture deck',0,0,x'',x'0a020801');
        INSERT INTO deck_config VALUES(1,'Fixture preset',0,0,x'');
        INSERT INTO notetypes VALUES(10,'Fixture Straße type',0,0,x'');
        INSERT INTO fields VALUES(10,0,'Front',x'');
        INSERT INTO fields VALUES(10,1,'Back',x'');
        INSERT INTO config VALUES('nextPos',0,0,x'31');
        CREATE TABLE fixture_opaque(id INTEGER PRIMARY KEY,payload BLOB);
        INSERT INTO fixture_opaque VALUES(9007199254740993,x'00ff0100');",
    )?;
    let mut template = TemplateConfig::default();
    template.q_format = "{{Front}}".into();
    template.a_format = "{{Back}}".into();
    c.execute(
        "INSERT INTO templates VALUES(10,0,'Fixture card',0,0,?1)",
        [ProtoBlob::new(template).to_bytes().into_owned()],
    )?;
    // Fail fixture generation if its live-name lookup no longer exercises
    // Unicode folding through the same declared index used by MCP validation.
    let (collation, id): (String, i64) = c.query_row(
        "SELECT coll,(SELECT id FROM notetypes INDEXED BY idx_notetypes_name
            WHERE name='Fixture STRASSE type' COLLATE unicase)
         FROM pragma_index_xinfo('idx_notetypes_name') WHERE key=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!((collation.as_str(), id), ("unicase", 10));
    Ok(())
}
fn inspect_uncommitted(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    meguri_sync_cloudflare::collection::unicase::register(&c)?;
    let count: i64 = c.query_row(
        "SELECT count(*) FROM tags WHERE tag COLLATE BINARY='uncommitted'",
        [],
        |r| r.get(0),
    )?;
    println!("{count}");
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let destination = args.next().ok_or("fixture output directory required")?;
    if destination == "inspect-uncommitted" {
        let path = args.next().ok_or("downloaded database path required")?;
        if args.next().is_some() {
            return Err("unexpected inspection argument".into());
        }
        return inspect_uncommitted(Path::new(&path));
    }
    fs::create_dir_all(&destination)?;
    let directory = Path::new(&destination);
    for variant in [
        "base",
        "oauth",
        "programs",
        "expression",
        "generated",
        "large",
        "review-analyzed",
        "review-renamed",
        "review-hostile-stats",
        "review-missing-notes",
        "review-missing-cards",
        "review-missing-revlog",
        "review-unsuitable",
    ] {
        fixture(&directory.join(format!("{variant}.sqlite")), variant)?;
    }
    Ok(())
}
