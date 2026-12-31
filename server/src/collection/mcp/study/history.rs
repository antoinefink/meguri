// SPDX-License-Identifier: MIT
//! Bounded point-write capture and compensating publication; no collection scans.
use super::super::management::images::{self, quote};
pub(super) use super::super::management::images::{Atom, Change, Layout};
use super::*;
use rusqlite::types::ValueRef;
use serde::{Deserialize, Serialize};
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Step {
    pub id: String,
    pub name: String,
    pub changes: Vec<Change>,
    pub totals: session::Totals,
    pub scope: Value,
    pub keep: Option<String>,
}
impl Step {
    pub fn label(&self) -> Value {
        json!({"step_id":self.id,"name":self.name})
    }
}
fn atom(v: ValueRef<'_>, bytes: &mut usize) -> Result<Atom> {
    *bytes += match v {
        ValueRef::Text(b) | ValueRef::Blob(b) => b.len(),
        _ => 8,
    };
    if *bytes > MAX_BYTES {
        return Err(Error::new("storage_unavailable"));
    }
    Ok(match v {
        ValueRef::Null => Atom::Null,
        ValueRef::Integer(n) => Atom::Integer(n),
        ValueRef::Real(n) => Atom::Real(n.to_bits()),
        ValueRef::Text(b) => Atom::Text(b.to_vec()),
        ValueRef::Blob(b) => Atom::Blob(b.to_vec()),
    })
}
fn layout(c: &Connection, name: &str) -> Result<Layout> {
    let mut q = c.prepare(&format!("PRAGMA main.table_info({})", quote(name)))?;
    let data = q
        .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, i64>(5)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let columns = data.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    let mut keys = data
        .iter()
        .enumerate()
        .filter(|(_, (_, pk))| *pk > 0)
        .map(|(i, (_, pk))| (*pk, i))
        .collect::<Vec<_>>();
    keys.sort();
    if columns.is_empty() || columns.len() > 256 || keys.is_empty() {
        return Err(Error::new("storage_unavailable"));
    }
    Ok(Layout {
        table: name.into(),
        columns,
        keys: keys.into_iter().map(|(_, i)| i).collect(),
    })
}
pub(crate) struct Capture {
    layouts: Vec<Layout>,
}
impl Capture {
    pub fn install(c: &Connection) -> Result<Self> {
        c.pragma_update(None, "temp_store", 2)?;
        c.execute_batch("PRAGMA temp.max_page_count=4096; CREATE TEMP TABLE study_budget(n INTEGER,b INTEGER); INSERT INTO study_budget VALUES(0,0)")?;
        let mut layouts = vec![];
        for table in crate::collection::schema::TABLES {
            let l = layout(c, table)?;
            let before = quote(&format!("study_before_{table}"));
            c.execute_batch(&format!(
                "CREATE TEMP TABLE {before} AS SELECT 0 AS study_present,* FROM main.{} WHERE 0",
                quote(table)
            ))?;
            let keys = l
                .keys
                .iter()
                .map(|i| {
                    format!(
                        "{}{}",
                        quote(&l.columns[*i]),
                        if *table == "tags" {
                            " COLLATE unicase"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            c.execute_batch(&format!(
                "CREATE INDEX temp.{} ON {before}({keys})",
                quote(&format!("study_keys_{table}"))
            ))?;
            for (event, alias, present) in [
                ("INSERT", "NEW", 0),
                ("UPDATE", "OLD", 1),
                ("DELETE", "OLD", 1),
            ] {
                let pred = l
                    .keys
                    .iter()
                    .map(|i| {
                        format!(
                            "{}{} IS {alias}.{}",
                            quote(&l.columns[*i]),
                            if *table == "tags" {
                                " COLLATE unicase"
                            } else {
                                ""
                            },
                            quote(&l.columns[*i])
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let values = l
                    .columns
                    .iter()
                    .map(|n| format!("{alias}.{}", quote(n)))
                    .collect::<Vec<_>>()
                    .join(",");
                let bytes = l
                    .columns
                    .iter()
                    .map(|n| format!("coalesce(octet_length({alias}.{}),8)", quote(n)))
                    .collect::<Vec<_>>()
                    .join("+");
                // SQLite always executes TEMP triggers, even with ENABLE_TRIGGER=0;
                // that switch continues to exclude all uploaded main programs.
                c.execute_batch(&format!("CREATE TEMP TRIGGER {} AFTER {event} ON main.{} WHEN NOT EXISTS(SELECT 1 FROM {before} WHERE {pred}) BEGIN
                    UPDATE study_budget SET n=n+1,b=b+({bytes});
                    SELECT CASE WHEN (SELECT n>{MAX_ROWS} OR b>{MAX_BYTES} FROM study_budget) THEN RAISE(ABORT,'study_capacity') END;
                    INSERT INTO {before} SELECT {present},{values}; END",quote(&format!("study_{table}_{event}")),quote(table)))?;
            }
            layouts.push(l);
        }
        Ok(Self { layouts })
    }
    /// Rows and bytes held as preimages so far. JSON makes them several times
    /// larger, so a batch must stop well before the limits above.
    pub fn used(&self, c: &Connection) -> Result<(i64, i64)> {
        Ok(c.query_row("SELECT n,b FROM temp.study_budget", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?)
    }
    pub fn changes(&self, c: &Connection) -> Result<Vec<Change>> {
        let mut result = vec![];
        let mut bytes = 0;
        for l in &self.layouts {
            let mut q = c.prepare(&format!(
                "SELECT * FROM temp.{}",
                quote(&format!("study_before_{}", l.table))
            ))?;
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                let present: bool = r.get(0)?;
                let old = (0..l.columns.len())
                    .map(|i| atom(r.get_ref(i + 1)?, &mut bytes))
                    .collect::<Result<Vec<_>>>()?;
                let key = l.keys.iter().map(|i| old[*i].clone()).collect::<Vec<_>>();
                let pred = l
                    .keys
                    .iter()
                    .map(|i| format!("{} IS ?", quote(&l.columns[*i])))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let sql = format!(
                    "SELECT {} FROM main.{} WHERE {pred}",
                    l.columns
                        .iter()
                        .map(|n| quote(n))
                        .collect::<Vec<_>>()
                        .join(","),
                    quote(&l.table)
                );
                let mut post = c.prepare(&sql)?;
                let mut rs = post.query(rusqlite::params_from_iter(key.iter()))?;
                let after = rs
                    .next()?
                    .map(|r| {
                        (0..l.columns.len())
                            .map(|i| atom(r.get_ref(i)?, &mut bytes))
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?;
                let before = present.then_some(old);
                if before != after {
                    result.push(Change {
                        layout: l.clone(),
                        key,
                        before,
                        after,
                    });
                }
            }
        }
        if serde_json::to_vec(&result)
            .map_err(|_| Error::new("storage_unavailable"))?
            .len()
            > MAX_BYTES
        {
            return Err(Error::new("storage_unavailable"));
        }
        Ok(result)
    }
}
pub(super) fn check(c: &Connection, changes: &[Change], after: bool) -> Result<()> {
    images::check(c, changes, after).map_err(|_| Error::new("undo_unavailable"))
}
pub(super) fn prune(c: &Connection, s: &mut session::Session) {
    for stack in [&mut s.undo, &mut s.redo] {
        let mut virtual_rows = std::collections::BTreeMap::<String, Option<Vec<Atom>>>::new();
        let mut cut = None;
        for (i, step) in stack.iter().enumerate().rev() {
            let valid = step.changes.iter().all(|ch| {
                let Ok(key) = serde_json::to_string(&(ch.layout.table.as_str(), &ch.key)) else {
                    return false;
                };
                match virtual_rows.get(&key) {
                    Some(row) => row == &ch.after,
                    None => check(c, std::slice::from_ref(ch), true).is_ok(),
                }
            });
            if !valid {
                cut = Some(i);
                break;
            }
            for ch in &step.changes {
                if let Ok(key) = serde_json::to_string(&(ch.layout.table.as_str(), &ch.key)) {
                    virtual_rows.insert(key, ch.before.clone());
                }
            }
        }
        if let Some(i) = cut {
            stack.drain(..=i);
        }
    }
}
pub(super) fn record(
    s: &mut session::Session,
    name: &str,
    changes: Vec<Change>,
    totals: session::Totals,
    scope: Value,
    keep: Option<String>,
) -> Result<()> {
    let changes = changes
        .into_iter()
        .filter(|ch| ch.layout.table != "col")
        .collect::<Vec<_>>();
    let step = Step {
        id: crate::crypto::random_token()?,
        name: name.into(),
        changes,
        totals,
        scope,
        keep,
    };
    s.redo.clear();
    s.undo.push(step);
    if s.undo.len() > 30 {
        s.undo.remove(0);
    }
    Ok(())
}
pub(super) fn compensate(c: &Connection, step: &Step, now: i64) -> Result<()> {
    check(c, &step.changes, true)?;
    if step.changes.is_empty() {
        return Ok(());
    }
    let stamps = super::super::write::Stamps::read(c, now)?;
    let mut restored = vec![];
    for ch in &step.changes {
        let l = &ch.layout;
        let pred = l
            .keys
            .iter()
            .map(|i| format!("{} IS ?", quote(&l.columns[*i])))
            .collect::<Vec<_>>()
            .join(" AND ");
        c.execute(
            &format!("DELETE FROM main.{} WHERE {pred}", quote(&l.table)),
            rusqlite::params_from_iter(ch.key.iter()),
        )?;
        if let Some(mut row) = ch.before.clone() {
            if ch.after.is_none() {
                let kind = match l.table.as_str() {
                    "cards" => Some(0),
                    "notes" => Some(1),
                    "decks" => Some(2),
                    _ => None,
                };
                if let (Some(kind), [Atom::Integer(id)]) = (kind, ch.key.as_slice()) {
                    restored.push((*id, kind));
                }
            }
            for (i, column) in l.columns.iter().enumerate() {
                if column == "usn" {
                    row[i] = Atom::Integer(i64::from(stamps.usn));
                }
                if matches!(column.as_str(), "mod" | "mtime_secs") {
                    let old = ch
                        .after
                        .as_ref()
                        .and_then(|r| r.get(i))
                        .and_then(|a| {
                            if let Atom::Integer(n) = a {
                                Some(*n)
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    let target = match &row[i] {
                        Atom::Integer(n) => *n,
                        _ => 0,
                    };
                    row[i] = Atom::Integer(
                        stamps
                            .seconds
                            .max(
                                old.checked_add(1)
                                    .ok_or_else(|| Error::new("storage_unavailable"))?,
                            )
                            .max(
                                target
                                    .checked_add(1)
                                    .ok_or_else(|| Error::new("storage_unavailable"))?,
                            ),
                    );
                }
            }
            c.execute(
                &format!(
                    "INSERT INTO main.{}({}) VALUES({})",
                    quote(&l.table),
                    l.columns
                        .iter()
                        .map(|n| quote(n))
                        .collect::<Vec<_>>()
                        .join(","),
                    vec!["?"; row.len()].join(",")
                ),
                rusqlite::params_from_iter(row.iter()),
            )?;
        } else if matches!(l.table.as_str(), "cards" | "decks") {
            let [Atom::Integer(id)] = ch.key.as_slice() else {
                return Err(Error::new("undo_unavailable"));
            };
            let kind = if l.table == "cards" { 0 } else { 2 };
            c.execute("INSERT INTO graves(oid,type,usn) VALUES(?1,?2,?3) ON CONFLICT(oid,type) DO UPDATE SET usn=excluded.usn",rusqlite::params![id,kind,stamps.usn])?;
        }
    }
    // A reused identity may already have had a grave before deletion. Clear it
    // after all preimages are restored; Capture retains these removals for redo.
    for (id, kind) in restored {
        c.execute(
            "DELETE FROM graves WHERE oid=?1 AND type=?2",
            rusqlite::params![id, kind],
        )?;
    }
    stamps.save(c)
}
/// A compensation changes publication columns. Only the nearest overlapping
/// postcondition on each stack follows those stamps; older virtual preimages
/// still describe the rows reached through intervening steps.
pub(super) fn rebase(stack: &mut [Step], changes: &[Change]) {
    for ch in changes {
        let prior = stack.iter_mut().rev().find_map(|step| {
            step.changes
                .iter_mut()
                .find(|prior| prior.layout == ch.layout && prior.key == ch.key)
        });
        let Some(prior) = prior else {
            continue;
        };
        if let (Some(a), Some(post)) = (&mut prior.after, &ch.after) {
            let stamp = |i: usize| {
                matches!(ch.layout.columns[i].as_str(), "usn" | "mod" | "mtime_secs")
            };
            if a.iter()
                .zip(post)
                .enumerate()
                .all(|(i, (a, b))| stamp(i) || a == b)
            {
                for i in 0..a.len() {
                    if stamp(i) {
                        a[i] = post[i].clone();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
