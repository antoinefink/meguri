// SPDX-License-Identifier: MIT
//! Bounded online reconciliation. Publication excludes reset/deletion, the media
//! lease excludes byte work, and backup work excludes unpublished manifests.
use crate::{accounts::{admission, PublicationBarrier}, storage::{self, owned as at}, DataRoot, Error, Result, Service};
use super::blobs::{generated, integrity};
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::BTreeSet, fs::{File, ReadDir}, sync::Arc};

const WINDOW: i64 = 30 * 86400;
const BATCH: usize = 128;
#[derive(Default)]
pub(crate) struct Cursor {
    after: String,
    scan: Option<Scan>,
    yield_scan: bool,
}
struct Scan {
    id: String,
    epoch: i64,
    directory: File,
    entries: ReadDir,
}
fn eligible(c: &Connection, id: &str, epoch: i64) -> Result<()> {
    admission(c)?;
    if !c.prepare("SELECT 1 FROM accounts WHERE id=?1 AND provisioning_state='ready'")?.exists([id])?
        || storage::reset::admitted_epoch(c,id)? != epoch {
        return Err(Error::new("storage_unavailable"));
    }
    Ok(())
}
fn reachable(c: &Connection, id: &str, blob: &str) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM media_names WHERE account_id=?1 AND blob=?2) OR EXISTS(SELECT 1 FROM backup_media WHERE account_id=?1 AND blob=?2)",params![id,blob],|r|r.get(0))?)
}
impl Service {
    /// One account, at most 128 directory entries per tick. The retained iterator
    /// progresses beyond live/unknown files without materializing a directory.
    /// Contended accounts keep their iterator and yield a tick to other accounts.
    pub(crate) async fn sweep_media(&self, at: i64) -> Result<()> {
        if at < 0 {return Err(integrity());}
        let Ok(mut cursor)=self.media_maintenance.clone().try_lock_owned() else {return Ok(());};
        let selected=if std::mem::take(&mut cursor.yield_scan) {None}
            else {cursor.scan.as_ref().map(|s|(s.id.clone(),s.epoch))};
        let (id,epoch)=match selected {
            Some(selected)=>selected,
            None=>{
                let after=cursor.after.clone();
                let retained=cursor.scan.as_ref().map(|s|s.id.clone());
                let selected=self.metadata.run(move |c| {
                    admission(c)?;
                    let id=c.query_row("SELECT id FROM accounts WHERE provisioning_state='ready' AND id>?1 AND (?2 IS NULL OR id<>?2) ORDER BY id LIMIT 1",params![after,retained],|r|r.get::<_,String>(0)).optional()?;
                    id.map(|id|Ok((id.clone(),storage::reset::epoch(c,&id)?))).transpose()
                }).await?;
                let Some(selected)=selected else {cursor.after.clear();return Ok(());};
                cursor.after=selected.0.clone();
                selected
            }
        };
        self.pause("media_cleanup_selected").await;
        let gate=self.barriers.get(&id)?;
        let Some(media)=gate.try_media_cleanup() else {cursor.yield_scan=true;return Ok(());};
        let Some(backup)=gate.try_backup() else {cursor.yield_scan=true;return Ok(());};
        // Never await publication with cleanup ownership, or block an upload
        // which already owns publication and is acquiring its byte-work lease.
        let Some(publication)=gate.try_enter() else {cursor.yield_scan=true;return Ok(());};
        #[cfg(feature="test-hooks")]
        let hooks=self.hooks.clone();
        self.metadata.files_try(move |root| {
            let _ownership: (Arc<PublicationBarrier>,_,_,_)=(gate,publication,media,backup);
            let mut c=storage::open(root.database(),false)?;
            c.busy_timeout(std::time::Duration::ZERO)?;
            let prior=if cursor.scan.as_ref().is_some_and(|s|s.id==id) {cursor.scan.take()} else {None};
            eligible(&c,&id,epoch)?;
            let mut scan=match prior {
                Some(scan)=>scan,
                None=>Scan {directory:root.media_directory(&id)?,entries:std::fs::read_dir(root.stores(&id)?.media)?,id:id.clone(),epoch},
            };
            let mut exhausted=false;
            let mut remove=BTreeSet::new();
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            eligible(&tx,&id,epoch)?;
            // A hot journal or interrupted initialization may prevent a read-only
            // pin inspection. Preserve indexed blobs and keep stage cleanup moving.
            #[cfg(meguri_native_server)]
            let safety_pinned=crate::collection::mcp::safety::media_pinned(&root,&id).unwrap_or(true);
            #[cfg(not(meguri_native_server))]
            let safety_pinned=false;
            // Offloaded files may already be absent. Retire a small metadata
            // batch as well, using the same reachability window and writer.
            if !safety_pinned && crate::backup_storage::catalog::supported(&tx)? {
                let mut q=tx.prepare("SELECT m.blob,m.retired_at FROM remote_media_offloads o JOIN media_blobs m USING(account_id,blob)
                    WHERE m.account_id=?1
                    AND NOT EXISTS(SELECT 1 FROM media_names n WHERE n.account_id=m.account_id AND n.blob=m.blob)
                    AND NOT EXISTS(SELECT 1 FROM backup_media b WHERE b.account_id=m.account_id AND b.blob=m.blob)
                    ORDER BY coalesce(m.retired_at,0),m.blob LIMIT 32")?;
                let rows=q.query_map([&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<i64>>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                drop(q);
                for (name,retired) in rows {
                    match retired {
                        None=>{tx.execute("UPDATE media_blobs SET retired_at=?3 WHERE account_id=?1 AND blob=?2",params![id,name,at])?;}
                        Some(retired) if at.checked_sub(retired).is_some_and(|age|age>=WINDOW)=>{
                            if root.stores(&id)?.media.join(&name).try_exists()? {
                                at::open(&scan.directory,&name,false,false)?;
                                remove.insert(name.clone());
                            }
                            tx.execute("DELETE FROM media_blobs WHERE account_id=?1 AND blob=?2",params![id,name])?;
                        }
                        _=>{},
                    }
                }
            }
            for _ in 0..BATCH {
                let Some(entry)=scan.entries.next() else {exhausted=true;break;};
                let entry=entry?;
                let Some(name)=entry.file_name().to_str().map(str::to_owned) else {continue;};
                if !generated(&name,"blob-") && !generated(&name,"stage-") {continue;}
                // Same nofollow/type/mode/link checks as exclusive recovery.
                at::open(&scan.directory,&name,false,false)?;
                let retired:Option<Option<i64>>=tx.query_row("SELECT retired_at FROM media_blobs WHERE account_id=?1 AND blob=?2",params![id,name],|r|r.get(0)).optional()?;
                match retired {
                    None=>{remove.insert(name);}, // No active producer can own it.
                    Some(_) if safety_pinned=>{},
                    Some(_) if crate::backup_storage::catalog::media_reclaimable(&tx,&id,&name)?=>{
                        // The committed remote reference already verified these
                        // bytes. Keep its native manifest and mark the offload
                        // durably in this writer before the owned unlink loop.
                        tx.execute("INSERT OR IGNORE INTO remote_media_offloads VALUES(?1,?2)",params![id,name])?;
                        remove.insert(name);
                    }
                    Some(retirement) if reachable(&tx,&id,&name)?=>{
                        if retirement.is_some() {
                            tx.execute("UPDATE media_blobs SET retired_at=NULL WHERE account_id=?1 AND blob=?2 AND retired_at IS NOT NULL",params![id,name])?;
                        }
                    }
                    Some(None)=>{
                        // Age from observed loss of reachability, never from
                        // blob creation or a backup's timestamp. Conservative
                        // after downtime; a backward clock cannot age a blob.
                        tx.execute("UPDATE media_blobs SET retired_at=?3 WHERE account_id=?1 AND blob=?2",params![id,name,at])?;
                    }
                    Some(Some(retired)) if at.checked_sub(retired).is_some_and(|age|age>=WINDOW)=>{
                        tx.execute("DELETE FROM media_blobs WHERE account_id=?1 AND blob=?2",params![id,name])?;
                        remove.insert(name);
                    }
                    _=>{},
                }
            }
            eligible(&tx,&id,epoch)?;
            tx.commit()?;
            // Durable metadata first. On interruption, startup sees generated
            // unindexed or durably offloaded bytes and completes removal.
            crate::accounts::phase("media_cleanup_after_metadata")?;
            #[cfg(feature="test-hooks")]
            tokio::runtime::Handle::current().block_on(hooks.hit("media_cleanup_after_metadata"));
            eligible(&c,&id,epoch)?;
            for name in remove {at::unlink(&scan.directory,&name)?;}
            // Keep at most one directory/iterator pair between ticks. A bypass
            // account gets a bounded batch without evicting the retained scan.
            // Once it finishes, visit its successor for a full scan even if a
            // bypass batch already advanced the account cursor past that ID.
            if exhausted && cursor.scan.is_none() {cursor.after=id.clone();}
            if !exhausted && cursor.scan.is_none() {cursor.scan=Some(scan);}
            Ok(())
        }).await
    }
    #[cfg(feature="test-hooks")]
    pub async fn maintain_media_at(&self, at: i64) -> Result<()> {self.sweep_media(at).await}
}
impl DataRoot {
    pub(crate) fn upgrade_media_retention(&self) -> Result<()> {
        self.check_initialized()?;
        let mut c=storage::open(self.database(),false)?;
        let version:i64=c.pragma_query_value(None,"user_version",|r|r.get(0))?;
        if matches!(version,7|8|9) {return Ok(());}
        if version!=6 {return Err(integrity());}
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch("ALTER TABLE media_blobs ADD COLUMN retired_at INTEGER CHECK(retired_at IS NULL OR (typeof(retired_at)='integer' AND retired_at>=0));
CREATE INDEX media_names_blob ON media_names(account_id,blob);
CREATE INDEX backup_media_blob ON backup_media(account_id,blob);
PRAGMA user_version=7;")?;
        crate::accounts::phase("media_retention_before_commit")?;
        tx.commit()?;
        self.check_initialized()
    }
}

#[cfg(all(test,feature="test-hooks"))]
mod tests {
    use super::*;
    #[test]
    fn retention_migration_is_atomic_reentrant_and_preserves_prior_validation() {
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        root.upgrade_media().unwrap();root.upgrade_deletions().unwrap();root.upgrade_oauth().unwrap();root.upgrade_resets().unwrap();root.upgrade_backups().unwrap();
        assert!(crate::test_hooks::storage_failure("media_retention_before_commit",||root.upgrade_media_retention()).is_err());
        let c=storage::open(root.database(),false).unwrap();
        assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),6);
        assert!(!c.prepare("SELECT 1 FROM pragma_table_info('media_blobs') WHERE name='retired_at'").unwrap().exists([]).unwrap());drop(c);
        root.check_initialized().unwrap();root.upgrade_media_retention().unwrap();root.upgrade_media_retention().unwrap();
        root.check_initialized().unwrap();
        let c=storage::open(root.database(),false).unwrap();
        assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),7);
    }
}
