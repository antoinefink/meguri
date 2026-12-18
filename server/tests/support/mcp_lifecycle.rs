// SPDX-License-Identifier: MIT
//! Generated private journal payloads, including unresolved intents and backups.
use rusqlite::{Connection, params, types::Value};
use std::path::{Path, PathBuf};

pub(super) struct Fixture {
    path: PathBuf,
    target: String,
    other: String,
    target_rows: Vec<Vec<Vec<Value>>>,
    other_rows: Vec<Vec<Vec<Value>>>,
}
const MARKER: &str = "generated-private-mcp-before-after-arguments-inverse";
const LEGACY_MARKER: &str = "generated-private-mcp-detached-legacy-overflow";

fn rows(path: &Path, account: &str) -> Vec<Vec<Vec<Value>>> {
    let c=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    [
        "SELECT * FROM mcp_plans WHERE account=?1 ORDER BY id",
        "SELECT * FROM mcp_operations WHERE account=?1 ORDER BY seq",
        "SELECT * FROM mcp_plan_claims WHERE substr(plan_id,1,length(?1)+1)=?1||':' ORDER BY plan_id",
    ].into_iter().map(|sql| {
        let mut q=c.prepare(sql).unwrap();
        let columns=q.column_count();
        let mapped=q.query_map([account],|r|(0..columns).map(|i|r.get(i)).collect()).unwrap();
        mapped.map(|r|r.unwrap()).collect()
    }).collect()
}
impl Fixture {
    pub(super) fn seed(owner: &Path, target: &str, other: &str) -> Self {
        let path=owner.join("state/mcp-operations.sqlite");
        let c=Connection::open(&path).unwrap();
        // Model older plaintext already flushed into main/overflow pages.
        c.pragma_update(None,"secure_delete",false).unwrap();
        let now=time::OffsetDateTime::now_utc().unix_timestamp();
        for account in [target,other] {
            let payload=if account==target {MARKER.repeat(400)} else {"generated-unrelated-history".repeat(400)};
            let body=serde_json::json!({"arguments":payload,"before":payload,"after":payload,"undo":payload}).to_string();
            c.execute("INSERT INTO mcp_plans VALUES(?1,?2,'generated-grant','generated-publication',?3,?4,?5)",params![format!("{account}:preview"),account,now+600,body,payload.as_bytes()]).unwrap();
            for status in ["prepared","indeterminate","committed","not_committed"] {
                let id=format!("{account}:{status}");
                c.execute("INSERT INTO mcp_operations(id,account,grant_id,publication,request_id,created,body,summary,status) VALUES(?1,?2,'generated-grant','generated-publication',?3,?4,?5,?6,?3)",params![id,account,status,now,body,payload]).unwrap();
                c.execute("INSERT INTO mcp_plan_claims VALUES(?1,?1)",[&id]).unwrap();
            }
        }
        // Legacy expiry detached overflow pages before secure_delete was
        // enabled. No remaining target row points to this plaintext at purge.
        let legacy=LEGACY_MARKER.repeat(8192);
        c.execute("INSERT INTO mcp_plans VALUES(?1,?2,'generated-grant','generated-publication',0,?3,?3)",params![format!("{target}:expired"),target,legacy]).unwrap();
        c.execute("DELETE FROM mcp_plans WHERE id=?1",[format!("{target}:expired")]).unwrap();
        let checkpoint:(i64,i64,i64)=c.query_row("PRAGMA wal_checkpoint(TRUNCATE)",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(checkpoint.0,0);
        assert!(c.query_row("PRAGMA freelist_count",[],|r|r.get::<_,i64>(0)).unwrap()>0);
        let bytes=std::fs::read(&path).unwrap();
        assert!(bytes.windows(LEGACY_MARKER.len()).any(|w|w==LEGACY_MARKER.as_bytes()));
        drop(c);
        let target_rows=rows(&path,target);
        let other_rows=rows(&path,other);
        Self {path,target:target.into(),other:other.into(),target_rows,other_rows}
    }
    pub(super) fn assert_retained(&self) {
        assert_eq!(rows(&self.path,&self.target),self.target_rows);
        self.assert_other();
    }
    // Stopped fixture for a recreate intent written by the old lifecycle,
    // which removed the account directory but retained the external journal.
    #[allow(dead_code)] // Deletion has no recreate phase.
    pub(super) fn restore_target_history(&self) {
        let mut c=Connection::open(&self.path).unwrap();
        let tx=c.transaction().unwrap();
        for (table,rows) in ["mcp_plans","mcp_operations","mcp_plan_claims"].into_iter().zip(&self.target_rows) {
            for row in rows {
                let placeholders=vec!["?";row.len()].join(",");
                tx.execute(&format!("INSERT INTO {table} VALUES({placeholders})"),rusqlite::params_from_iter(row)).unwrap();
            }
        }
        tx.commit().unwrap();
        self.assert_retained();
    }
    pub(super) fn assert_other(&self) {
        assert_eq!(rows(&self.path,&self.other),self.other_rows);
    }
    pub(super) fn assert_purged(&self) {
        assert!(rows(&self.path,&self.target).iter().all(Vec::is_empty));
        self.assert_other();
        for suffix in ["","-wal","-journal"] {
            let path=PathBuf::from(format!("{}{suffix}",self.path.display()));
            match std::fs::read(path) {
                Ok(bytes)=>for marker in [MARKER,LEGACY_MARKER] {
                    assert!(!bytes.windows(marker.len()).any(|w|w==marker.as_bytes()),"retained generated journal marker ({suffix})");
                },
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                Err(e)=>panic!("fixture journal read: {e}"),
            }
        }
    }
}
