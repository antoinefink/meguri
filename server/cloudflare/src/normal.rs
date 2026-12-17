// SPDX-License-Identifier: MIT
use crate::{
    Error, Result,
    authority::{self, Authority},
    collection::{changes, chunks, graves, sanity},
    files::File,
    invalid,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::value::RawValue;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Graves,
    Sending,
    Receiving,
    Sanity,
    Finish,
}
pub(crate) fn unsupported() -> Error {
    Error::new("unsupported_normal_case")
}
fn conflict() -> Error {
    Error::new("invalid_session")
}
fn snapshot_index(db: &Connection, table: &str) -> Result<String> {
    // Names are uploaded data. Prefer the native name only after checking the
    // actual table, leading key, collation and absence of a partial predicate.
    let mut q = db.prepare(&format!("PRAGMA main.index_list(\"{table}\")"))?;
    let mut indexes = q
        .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, bool>(4)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    indexes.sort_by_key(|(name, _)| name != &format!("ix_{table}_usn"));
    for (name, partial) in indexes {
        if partial {
            continue;
        }
        let quoted = format!("\"{}\"", name.replace('"', "\"\""));
        let mut q = db.prepare(&format!("PRAGMA main.index_xinfo({quoted})"))?;
        let mut rows = q.query([])?;
        let mut leading = false;
        let mut expression = false;
        while let Some(r) = rows.next()? {
            let cid: i64 = r.get(1)?;
            if cid == -2 {
                expression = true;
            }
            if r.get::<_, i64>(0)? == 0 {
                leading = cid >= 0
                    && r.get::<_, Option<String>>(2)?.as_deref() == Some("usn")
                    && r.get::<_, String>(4)?.eq_ignore_ascii_case("BINARY")
                    && r.get::<_, bool>(5)?;
            }
        }
        if leading && !expression {
            return Ok(quoted);
        }
    }
    Err(unsupported())
}
fn bounded_lookup(db: &Connection, table: &str, sql: &str, bound: i64) -> Result<()> {
    let mut q = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    let plans = q
        .query_map([bound], |r| r.get::<_, String>(3))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if plans.iter().any(|p| p.starts_with("SEARCH a ")) {
        return Ok(());
    }
    // ANALYZE can legitimately prefer a scan of a tiny table, even for an
    // integer primary key. Never trust uploaded estimates to establish size:
    // this probe visits at most 33 real rows, including with hostile stats.
    let larger = db
        .query_row(
            &format!("SELECT 1 FROM main.{table} NOT INDEXED LIMIT 1 OFFSET 32"),
            [],
            |_| Ok(()),
        )
        .optional()?;
    if larger.is_none() {
        Ok(())
    } else {
        Err(unsupported())
    }
}
pub(crate) struct Round {
    pub db: Connection,
    pub usn: i32,
    pub min_usn: i32,
    pub newer: bool,
    pub cursor: [Option<i64>; 3],
    pub exhausted: [bool; 3],
    pub turn: usize,
    phase: Phase,
    key: String,
    original: Authority,
    completed: f64,
}
impl Drop for Round {
    fn drop(&mut self) {
        let _ = self.db.execute_batch("ROLLBACK");
    }
}
impl Round {
    fn require(&self, p: Phase) -> Result<()> {
        if self.phase == p {
            Ok(())
        } else {
            Err(conflict())
        }
    }
    fn snapshot_rows(&mut self) -> Result<()> {
        // Network phases forbid incoming row mutations until all outgoing rows
        // have been sent. Copy only IDs; views name only validated main tables.
        // Enabling our temporary views must not authorize uploaded programs.
        for (table, cols) in [
            ("notes", "guid,mid,mod,usn,tags,flds,sfld,csum,flags,data"),
            (
                "cards",
                "nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data",
            ),
            ("revlog", "cid,usn,ease,ivl,lastIvl,factor,time,type"),
        ] {
            let index = snapshot_index(&self.db, table)?;
            let snapshot =
                format!("SELECT a.id FROM main.{table} a INDEXED BY {index} WHERE a.usn>=?1");
            bounded_lookup(&self.db, table, &snapshot, i64::from(self.min_usn))?;
            self.db.execute_batch(&format!(
                "CREATE TEMP TABLE pending_{table}(id INTEGER PRIMARY KEY)"
            ))?;
            // Probe the actual chunk join, rather than an unrelated id>0
            // range. NOT INDEXED prevents stats from selecting a foreign index.
            bounded_lookup(
                &self.db,
                table,
                &format!(
                    "SELECT a.id FROM temp.pending_{table} p CROSS JOIN main.{table} a NOT INDEXED ON a.id=p.id WHERE p.id>?1 ORDER BY p.id LIMIT 1"
                ),
                0,
            )?;
            self.db.execute(
                &format!("INSERT INTO temp.pending_{table} {snapshot}"),
                [self.min_usn],
            )?;
            self.db.execute_batch(&format!("CREATE TEMP VIEW outgoing_{table} AS SELECT p.id AS id,{cols} FROM temp.pending_{table} p CROSS JOIN main.{table} a NOT INDEXED ON a.id=p.id"))?;
        }
        self.db
            .authorizer(Some(|context: rusqlite::hooks::AuthContext<'_>| {
                use rusqlite::hooks::{AuthAction, Authorization};
                let allowed = match context.accessor {
                    Some(view @ ("outgoing_notes" | "outgoing_cards" | "outgoing_revlog")) => {
                        match context.action {
                            AuthAction::Select => true,
                            AuthAction::Read { table_name, .. } => {
                                let table = view.trim_start_matches("outgoing_");
                                context.database_name == Some("main") && table_name == table
                                    || context.database_name == Some("temp")
                                        && table_name.strip_prefix("pending_") == Some(table)
                            }
                            _ => false,
                        }
                    }
                    Some(_) => false,
                    None => match context.action {
                        AuthAction::Select | AuthAction::Transaction { .. } => true,
                        AuthAction::Read { table_name, .. } => {
                            context.database_name == Some("main")
                                && crate::collection::schema::TABLES.contains(&table_name)
                                || context.database_name == Some("temp")
                                    && matches!(
                                        table_name,
                                        "pending_notes"
                                            | "pending_cards"
                                            | "pending_revlog"
                                            | "outgoing_notes"
                                            | "outgoing_cards"
                                            | "outgoing_revlog"
                                    )
                        }
                        AuthAction::Insert { table_name }
                        | AuthAction::Delete { table_name }
                        | AuthAction::Update { table_name, .. } => {
                            context.database_name == Some("main")
                                && crate::collection::schema::TABLES.contains(&table_name)
                        }
                        AuthAction::Function { function_name } => {
                            matches!(function_name, "count" | "length" | "coalesce")
                        }
                        _ => false,
                    },
                };
                if allowed {
                    Authorization::Allow
                } else {
                    Authorization::Deny
                }
            }))?;
        self.db.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW,
            true,
        )?;
        Ok(())
    }
    fn receiving(&mut self) -> Result<()> {
        self.db.set_db_config(
            rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_VIEW,
            false,
        )?;
        self.db.authorizer(
            None::<fn(rusqlite::hooks::AuthContext<'_>) -> rusqlite::hooks::Authorization>,
        )?;
        for table in ["notes", "cards", "revlog"] {
            self.db.execute_batch(&format!(
                "DROP VIEW temp.outgoing_{table}; DROP TABLE temp.pending_{table}"
            ))?;
        }
        self.phase = Phase::Receiving;
        Ok(())
    }
    pub(crate) fn recheck(&self, metadata: &Connection) -> Result<()> {
        authority::recheck(metadata, &self.original)
    }
    fn owns(&self, a: &Authority, key: &str) -> bool {
        self.key == key
            && self.original.id == a.id
            && self.original.generation == a.generation
            && self.original.epoch == a.epoch
            && self.original.revision == a.revision
            && self.original.current == a.current
    }
}
#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "host")]
unsafe extern "C" {
    fn monotonic_ms() -> f64;
}
fn tick() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        unsafe { monotonic_ms() }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}
pub(crate) fn expire(state: &mut Option<Round>) {
    if state
        .as_ref()
        .is_some_and(|r| tick() < r.completed || tick() - r.completed >= crate::LEASE_MS as f64)
    {
        state.take();
    }
}
#[derive(Deserialize)]
struct Start {
    #[serde(rename = "minUsn")]
    min: i32,
    lnewer: bool,
    graves: Box<RawValue>,
}
#[derive(Deserialize)]
struct Graves {
    chunk: graves::Graves,
}
#[derive(Deserialize)]
struct Changes {
    changes: changes::Changes,
}
#[derive(Deserialize)]
struct Chunk {
    chunk: chunks::Chunk,
}
#[derive(Deserialize)]
struct Sanity {
    client: sanity::Counts,
}
#[derive(Deserialize)]
struct Empty {}
fn encode(v: &impl serde::Serialize) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(v)?;
    if bytes.len() as u64 > crate::JSON_LIMIT {
        return Err(Error::new("request_too_large"));
    }
    Ok(bytes)
}
pub(crate) fn execute(
    state: &mut Option<Round>,
    metadata: &Connection,
    a: Authority,
    key: &str,
    method: &str,
    bytes: Result<Vec<u8>>,
    now: i64,
) -> Result<Vec<u8>> {
    expire(state);
    if key.is_empty() || key.len() > 256 {
        return Err(invalid());
    }
    let owns = state.as_ref().is_some_and(|r| r.owns(&a, key));
    if method != "start" && !owns {
        return Err(conflict());
    }
    if method == "start" && state.as_ref().is_some_and(|r| r.original.id != a.id) {
        return Err(Error::new("rate_limited"));
    }
    let result = (|| {
        if owns {
            // The connection survives network phases; its VM budget is per request.
            let mut ticks = 0u32;
            state.as_mut().ok_or_else(conflict)?.db.progress_handler(
                10_000,
                Some(move || {
                    ticks += 1;
                    ticks > 20_000
                }),
            )?;
        }
        let bytes = bytes?;
        if method == "start" {
            let start: Start = crate::codec::json(&bytes)?;
            if start.graves.get() != "null" {
                return Err(invalid());
            }
            // A valid start replaces only this authority's retained work. The
            // host reserves the single writer before reading a streamed start.
            state.take();
            let db = authority::connection(&a.current, false)?;
            db.execute_batch("BEGIN IMMEDIATE")?;
            let usn: i32 = db.query_row("SELECT usn FROM col WHERE id=1", [], |r| r.get(0))?;
            usn.checked_add(1)
                .ok_or(Error::new("storage_unavailable"))?;
            let round = Round {
                db,
                usn,
                min_usn: start.min,
                newer: start.lnewer,
                cursor: [None; 3],
                exhausted: [false; 3],
                turn: 0,
                phase: Phase::Graves,
                key: key.into(),
                original: a.clone(),
                completed: tick(),
            };
            let response = encode(&graves::outgoing(&round.db, round.min_usn)?)?;
            *state = Some(round);
            return Ok(response);
        }
        let r = state.as_mut().ok_or_else(conflict)?;
        let output = match method {
            "applyGraves" => {
                r.require(Phase::Graves)?;
                let g: Graves = crate::codec::json(&bytes)?;
                graves::apply(&r.db, g.chunk, r.usn)?;
                encode(&())?
            }
            "applyChanges" => {
                r.require(Phase::Graves)?;
                let c: Changes = crate::codec::json(&bytes)?;
                r.snapshot_rows()?;
                let out = encode(&changes::outgoing(&r.db, r.min_usn, r.newer)?)?;
                changes::apply(r, c.changes)?;
                r.phase = Phase::Sending;
                out
            }
            "chunk" => {
                r.require(Phase::Sending)?;
                let _: Empty = crate::codec::json(&bytes)?;
                let c = chunks::outgoing(r)?;
                if c["done"] == true {
                    r.receiving()?;
                }
                encode(&c)?
            }
            "applyChunk" => {
                r.require(Phase::Receiving)?;
                let c: Chunk = crate::codec::json(&bytes)?;
                let done = c.chunk.done;
                chunks::apply(r, c.chunk)?;
                if done {
                    r.phase = Phase::Sanity;
                }
                encode(&())?
            }
            "sanityCheck2" => {
                r.require(Phase::Sanity)?;
                let c: Sanity = crate::codec::json(&bytes)?;
                let c = c.client.compared();
                let s = sanity::counts(&r.db)?;
                let ok = c == s;
                let out =
                    encode(&serde_json::json!({"status":if ok {"ok"} else {"bad"},"c":c,"s":s}))?;
                if ok {
                    r.phase = Phase::Finish;
                    r.completed = tick();
                } else {
                    state.take();
                }
                return Ok(out);
            }
            "finish" => {
                r.require(Phase::Finish)?;
                let _: Empty = crate::codec::json(&bytes)?;
                authority::recheck(metadata, &r.original)?;
                let committed: i64 =
                    r.db.query_row("SELECT mod FROM col WHERE id=1", [], |r| r.get(0))?;
                let stamp = committed.max(now);
                let next = r
                    .usn
                    .checked_add(1)
                    .ok_or(Error::new("storage_unavailable"))?;
                let revision = a
                    .revision
                    .checked_add(1)
                    .ok_or(Error::new("storage_unavailable"))?;
                r.db.execute(
                    "UPDATE col SET mod=?1,ls=?1,usn=?2 WHERE id=1",
                    params![stamp, next],
                )?;
                r.db.execute_batch("COMMIT")?;
                File::open(&a.current)?.publish()?;
                if metadata.execute(
                    "UPDATE accounts SET revision=?1 WHERE id=?2 AND revision=?3 AND current=?4",
                    params![revision, a.id, a.revision, a.current],
                )? != 1
                {
                    return Err(conflict());
                }
                state.take();
                return encode(&stamp);
            }
            "abort" => {
                let _: Empty = crate::codec::json(&bytes)?;
                state.take();
                return encode(&());
            }
            _ => return Err(Error::new("route_not_found")),
        };
        if let Some(r) = state {
            r.completed = tick();
        }
        Ok(output)
    })();
    if result.is_err()
        && (owns || method == "start" && state.as_ref().is_some_and(|r| r.owns(&a, key)))
    {
        state.take();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    };

    #[test]
    fn sparse_snapshots_stay_bounded_with_hostile_statistics_and_exact_ids() {
        let mut db = Connection::open_in_memory().unwrap();
        authority::harden(&mut db).unwrap();
        db.execute_batch(include_str!("../../src/collection/schema.sql"))
            .unwrap();
        db.execute_batch(
            "WITH RECURSIVE n(id) AS (VALUES(1) UNION ALL SELECT id+1 FROM n WHERE id<32768)
            INSERT INTO cards SELECT id,1,1,0,1,0,2,2,1,1,2500,1,0,0,0,0,0,'{}' FROM n;
            INSERT INTO cards SELECT -9223372036854775808,1,1,0,1,1,2,2,1,1,2500,1,0,0,0,0,0,'{}';
            INSERT INTO cards SELECT 0,1,1,0,1,1,2,2,1,1,2500,1,0,0,0,0,0,'{}';
            INSERT INTO cards SELECT 9223372036854775807,1,1,0,1,1,2,2,1,1,2500,1,0,0,0,0,0,'{}';
            ANALYZE;
            UPDATE sqlite_stat1 SET stat='1000000000 1000000000' WHERE tbl='cards';
            ANALYZE sqlite_schema;",
        )
        .unwrap();
        let ticks = Arc::new(AtomicU64::new(0));
        let observed = ticks.clone();
        db.progress_handler(
            1,
            Some(move || {
                observed.fetch_add(1, Relaxed);
                false
            }),
        )
        .unwrap();
        let original = Authority {
            id: "synthetic".into(),
            generation: 1,
            epoch: 1,
            current: "synthetic".into(),
            revision: 0,
        };
        let mut r = Round {
            db,
            usn: 1,
            min_usn: 1,
            newer: true,
            cursor: [None; 3],
            exhausted: [false; 3],
            turn: 0,
            phase: Phase::Graves,
            key: "synthetic".into(),
            original,
            completed: 0.0,
        };
        r.snapshot_rows().unwrap();
        assert!(
            ticks.load(Relaxed) < 30_000,
            "sparse snapshot scanned unchanged rows: {}",
            ticks.load(Relaxed)
        );
        let mut q =
            r.db.prepare("SELECT id FROM temp.pending_cards ORDER BY id")
                .unwrap();
        let ids = q
            .query_map([], |r| r.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(ids, [i64::MIN, 0, i64::MAX]);
    }

    #[test]
    fn tiny_scan_allowance_uses_real_rows_and_keeps_usn_index_requirement() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE cards(id INTEGER,usn INTEGER);
            INSERT INTO cards VALUES(1,0); ANALYZE;",
        )
        .unwrap();
        assert_eq!(
            snapshot_index(&db, "cards").unwrap_err().code,
            "unsupported_normal_case"
        );
        let sql = "SELECT a.id FROM main.cards a NOT INDEXED WHERE a.id=?1";
        bounded_lookup(&db, "cards", sql, 1).unwrap();
        db.execute_batch(
            "WITH RECURSIVE n(id) AS (VALUES(2) UNION ALL SELECT id+1 FROM n WHERE id<33)
            INSERT INTO cards SELECT id,0 FROM n;
            UPDATE sqlite_stat1 SET stat='1' WHERE tbl='cards'; ANALYZE sqlite_schema;",
        )
        .unwrap();
        assert_eq!(
            bounded_lookup(&db, "cards", sql, 1).unwrap_err().code,
            "unsupported_normal_case"
        );
    }
}
