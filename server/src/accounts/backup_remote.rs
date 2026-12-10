// SPDX-License-Identifier: MIT
//! Runs under BackupWork, never across publication or a metadata worker. Each
//! detached transfer retains DataRoot and its account lease through final I/O.
use super::*;
use super::backups::*;
use crate::{collection::schema, storage::backups as store, media::blobs, storage::owned as at};
use std::collections::BTreeMap;
use crate::backup_storage::{catalog, s3::{S3, CHUNK_BYTES, unavailable}};
use catalog::Object;
use std::{fs::File, io::{Read, Seek, SeekFrom, Write}};
use sha2::{Digest, Sha256};

fn key(namespace: &str,id: &str,object: &Object,chunk: u64) -> Result<String> {
    for token in [namespace,id,object.generation.as_str()] {crypto::bearer(token).map_err(|_|unavailable())?;}
    if !matches!(object.kind.as_str(),"collection"|"media") || object.bytes==0
        || object.bytes>i64::MAX as u64 || chunk>=object.bytes.div_ceil(CHUNK_BYTES) {return Err(unavailable());}
    Ok(format!("{namespace}/{id}/{}/{}/{chunk:016x}",object.kind,object.generation))
}
async fn disk<T: Send+'static>(root: Arc<crate::DataRoot>,work: Arc<BackupWork>,job: impl FnOnce(&crate::DataRoot)->Result<T>+Send+'static) -> Result<T> {
    backup_files(root,move |r| {let _work=work;job(r)}).await
}
async fn configured(root: Arc<crate::DataRoot>,work: Arc<BackupWork>) -> Result<Option<(crate::backup_storage::Destination,String)>> {
    disk(root,work,|r|catalog::destination(&crate::storage::open(r.database(),false)?)).await
}
/// A verified object is immutable. New attempts always get a new generation;
/// abandoned planned objects are left to GC, including after account removal.
async fn upload(
    root: Arc<crate::DataRoot>,work: Arc<BackupWork>,s3: &S3,namespace: &str,
    id: &str,epoch: i64,kind: &str,identity: &str,bytes: u64,digest: &[u8],content: Option<blobs::Content>,
) -> Result<Object> {
    work.check_running()?;
    let (a,k,i,h)=(id.to_owned(),kind.to_owned(),identity.to_owned(),digest.to_vec());
    let gate=work.gate.clone();let guard=gate.enter().await;
    let planned=disk(root.clone(),work.clone(),move |r| {
        let _publication=(gate,guard);
        let mut c=crate::storage::open(r.database(),false)?;
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        eligible(&tx,&a,epoch)?;
        let existing=tx.query_row("SELECT generation,kind,identity,size,sha256 FROM remote_objects WHERE account_id=?1 AND kind=?2 AND identity=?3 AND state=1 LIMIT 1",params![a,k,i],catalog::decode).optional()?;
        if let Some(o)=existing {
            if o.bytes!=bytes || o.digest!=h {return Err(unavailable());}return Ok((o,None));
        }
        let object=Object {generation:crypto::random_token()?,kind:k.clone(),identity:i.clone(),bytes,digest:h};
        tx.execute("INSERT INTO remote_objects(account_id,kind,identity,generation,size,sha256,state) VALUES(?1,?2,?3,?4,?5,?6,0)",params![a,k,i,object.generation,i64::try_from(bytes).map_err(|_|unavailable())?,object.digest])?;
        // Already-open descriptor survives a concurrent reset's unlink. If the
        // directory has already gone, fail closed with the planned row durable.
        tx.commit()?;
        let file=if k=="collection" {r.backup_file(&a,&i)?} else {r.media_blob(&a,&i)?};
        Ok((object,Some(file)))
    }).await?;
    let (object,file)=planned;
    let Some(mut file)=file else {return Ok(object);};
    let expected=(object.bytes,object.digest.clone());
    file=disk(root.clone(),work.clone(),move |_| {
        if let Some(content)=content {blobs::verify(&mut file,&content)?;}
        if store::digest(&mut file)?!=expected {return Err(unavailable());}Ok(file)
    }).await?;
    let mut offset=0;let mut ordinal=0;let mut verified=Sha256::new();
    while offset<bytes {
        work.check_running()?;
        let n=(bytes-offset).min(CHUNK_BYTES) as usize;
        let (next,chunk)=disk(root.clone(),work.clone(),move |_| {
            let mut chunk=vec![0;n];file.read_exact(&mut chunk)?;Ok((file,chunk))
        }).await?;file=next;
        let object_key=key(namespace,id,&object,ordinal)?;
        let a=id.to_owned();let generation=object.generation.clone();
        // Admission is durable before PUT, including an uncertain timeout. The
        // account lease stays held, but no publication/writer spans provider I/O.
        disk(root.clone(),work.clone(),move |r| {
            let mut c=crate::storage::open(r.database(),false)?;
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            eligible(&tx,&a,epoch)?;
            if tx.execute("UPDATE remote_objects SET attempted_chunks=?3,put_admitted_at=?4 WHERE account_id=?1 AND generation=?2 AND state=0 AND attempted_chunks=?5",params![a,generation,(ordinal+1) as i64,now(),ordinal as i64])?!=1 {return Err(unavailable());}
            tx.commit()?;Ok(())
        }).await?;
        work.check_running()?;
        s3.put(&object_key,chunk.clone()).await?;
        work.check_running()?;
        let read=s3.get(&object_key,n as u64).await?;
        if read!=chunk {return Err(unavailable());}verified.update(&read);
        offset+=n as u64;ordinal+=1;
    }
    if verified.finalize().as_slice()!=object.digest.as_slice() {return Err(unavailable());}
    let a=id.to_owned();let o=object.clone();
    let gate=work.gate.clone();let guard=gate.enter().await;
    disk(root,work,move |r| {
        let _publication=(gate,guard);
        let mut c=crate::storage::open(r.database(),false)?;
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        eligible(&tx,&a,epoch)?;
        if tx.execute("UPDATE remote_objects SET state=1 WHERE account_id=?1 AND generation=?2 AND state=0 AND attempted_chunks=?3",params![a,o.generation,o.bytes.div_ceil(CHUNK_BYTES) as i64])?!=1 {return Err(unavailable());}
        tx.commit()?;Ok(())
    }).await?;
    Ok(object)
}
async fn upload_point(root: Arc<crate::DataRoot>,work: Arc<BackupWork>,id: String,epoch: i64,point: store::Point,media: &BTreeMap<String,blobs::Content>) -> Result<Option<Vec<Object>>> {
    let Some((destination,namespace))=configured(root.clone(),work.clone()).await? else {return Ok(None);};
    let s3=S3::new(destination)?;
    let mut objects=vec![upload(root.clone(),work.clone(),&s3,&namespace,&id,epoch,"collection",&point.payload,point.bytes,&point.digest,None).await?];
    let mut seen=std::collections::BTreeSet::new();
    for content in media.values() {
        work.check_running()?;
        if !seen.insert(content.blob.clone()) {continue;}
        objects.push(upload(root.clone(),work.clone(),&s3,&namespace,&id,epoch,"media",&content.blob,content.size,&content.sha256,Some(content.clone())).await?);
    }
    Ok(Some(objects))
}
impl Service {
    pub(super) async fn upload_capture(&self,id: String,mut captured: Capture,work: Arc<BackupWork>) -> Result<Capture> {
        let root=self.metadata.owner();
        // Own the capture's scratch reservations too while an upload is pending.
        tokio::spawn(async move {
            let point=store::Point {summary:captured.point.summary.clone(),payload:captured.point.payload.clone(),bytes:captured.point.bytes,digest:captured.point.digest.clone()};
            let media=std::mem::take(&mut captured.media);
            captured.remote=upload_point(root,work,id,captured.epoch,point,&media).await?;
            captured.media=media;
            Ok(captured)
        }).await.map_err(|_|unavailable())?
    }
    pub(super) async fn migrate_remote(&self,id: String,epoch: i64,work: Arc<BackupWork>) -> Result<()> {
        let root=self.metadata.owner();let budget=self.temp.clone();
        tokio::spawn(async move {
            work.check_running()?;
            if configured(root.clone(),work.clone()).await?.is_none() {return Ok(());}
            // Retry a bounded number; each failed point is independent.
            let a=id.clone();
            let points=disk(root.clone(),work.clone(),move |r| {
                let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                let mut q=c.prepare("SELECT id FROM backup_points p WHERE account_id=?1 AND NOT EXISTS(SELECT 1 FROM remote_points r WHERE r.account_id=p.account_id AND r.backup_id=p.id) ORDER BY coalesce((SELECT attempts FROM remote_migration_attempts a WHERE a.account_id=p.account_id AND a.backup_id=p.id),0),created_at,id LIMIT 2")?;
                Ok(q.query_map([a],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
            }).await?;
            for point_id in points {
                work.check_running()?;
                let outcome=async {
                    let a=id.clone();let p=point_id.clone();
                    let budget=budget.clone();
                    let (point,media,_manifest_hold)=disk(root.clone(),work.clone(),move |r| {
                        let mut c=crate::storage::open(r.database(),false)?;
                        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        eligible(&tx,&a,epoch)?;store::point(&tx,&a,&p)?;
                        tx.execute("INSERT INTO remote_migration_attempts VALUES(?1,?2,1) ON CONFLICT(account_id,backup_id) DO UPDATE SET attempts=attempts+1",params![a,p])?;
                        // Admission advances the durable queue before any file or
                        // provider I/O, even when this independent attempt fails.
                        tx.commit()?;
                        let bytes:i64=c.query_row("SELECT coalesce(sum(4*length(CAST(name AS BLOB))+2048),0) FROM backup_media WHERE account_id=?1 AND backup_id=?2",params![a,p],|r|r.get(0))?;
                        let hold=budget.reserve(u64::try_from(bytes).ok().and_then(|b|b.checked_add(4096)).ok_or_else(unavailable)?)?;
                        Ok((store::point(&c,&a,&p)?,store::media(&c,&a,Some(&p))?,hold))
                    }).await?;
                    let objects=upload_point(root.clone(),work.clone(),id.clone(),epoch,point,&media).await?.ok_or_else(unavailable)?;
                    let a=id.clone();let p=point_id.clone();let gate=work.gate.clone();let guard=gate.enter().await;
                    disk(root.clone(),work.clone(),move |r| {
                        let _publication=(gate,guard);
                        let mut c=crate::storage::open(r.database(),false)?;let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        eligible(&tx,&a,epoch)?;store::point(&tx,&a,&p)?;
                        catalog::publish(&tx,&a,&p,&objects)?;tx.commit()?;
                        r.cleanup_backups(&c,&a)
                    }).await
                }.await;
                if let Err(error)=outcome {
                    work.check_running()?;
                    if error.code=="backup_stopped" {return Err(error);}
                    eprintln!("backup phase=migrate outcome=unavailable");
                }
            }
            Ok(())
        }).await.map_err(|_|unavailable())?
    }
    pub(super) async fn remote_gc(&self,id: String,work: Arc<BackupWork>) -> Result<()> {
        let root=self.metadata.owner();
        tokio::spawn(async move {
            work.check_running()?;
            let Some((destination,namespace))=configured(root.clone(),work.clone()).await? else {return Ok(());};
            let s3=S3::new(destination)?;
            let a=id.clone();let gate=work.gate.clone();let guard=gate.enter().await;
            let objects=disk(root.clone(),work.clone(),move |r| {
                let _publication=(gate,guard);
                let mut c=crate::storage::open(r.database(),false)?;let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                admission(&tx)?;
                tx.execute("UPDATE remote_objects SET state=2 WHERE account_id=?1 AND (state<>0 OR attempted_chunks=0 OR put_admitted_at<=?2) AND NOT EXISTS(SELECT 1 FROM remote_refs r WHERE r.account_id=remote_objects.account_id AND r.generation=remote_objects.generation)",params![a,now().saturating_sub(600)])?;
                let mut q=tx.prepare("SELECT generation,kind,identity,size,sha256,deleted_chunks,attempted_chunks FROM remote_objects WHERE account_id=?1 AND state=2 ORDER BY gc_attempts,generation LIMIT 2")?;
                let result=q.query_map([a],|r|Ok((catalog::decode(r)?,r.get::<_,i64>(5)?,r.get::<_,i64>(6)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                drop(q);tx.commit()?;Ok(result)
            }).await?;
            let mut failed=None;
            for (object,deleted,attempted) in objects {
                work.check_running()?;
                if deleted<0 || attempted<deleted || attempted as u64>object.bytes.div_ceil(CHUNK_BYTES) {return Err(unavailable());}
                let a=id.clone();let generation=object.generation.clone();
                // Durable scheduling precedes I/O, so a failed early key or a
                // process restart cannot starve the next bounded candidates.
                disk(root.clone(),work.clone(),move |r| {
                    let c=crate::storage::open(r.database(),false)?;
                    if c.execute("UPDATE remote_objects SET gc_attempts=gc_attempts+1 WHERE account_id=?1 AND generation=?2 AND state=2",params![a,generation])?!=1 {return Err(unavailable());}
                    Ok(())
                }).await?;
                let count=attempted as u64;let mut next=deleted as u64;
                for _ in 0..8 {
                    if next==count {break;}
                    work.check_running()?;
                    if let Err(error)=s3.delete(&key(&namespace,&id,&object,next)?).await {
                        failed=Some(error);
                        break; // Preserve this cursor; still try other generations.
                    }
                    next+=1;
                    let a=id.clone();let generation=object.generation.clone();
                    disk(root.clone(),work.clone(),move |r| {
                        let c=crate::storage::open(r.database(),false)?;
                        c.execute("UPDATE remote_objects SET deleted_chunks=?3 WHERE account_id=?1 AND generation=?2 AND state=2",params![a,generation,next as i64])?;Ok(())
                    }).await?;
                }
                if next==count {
                    let a=id.clone();let generation=object.generation;
                    disk(root.clone(),work.clone(),move |r| {
                        let c=crate::storage::open(r.database(),false)?;
                        c.execute("DELETE FROM remote_objects WHERE account_id=?1 AND generation=?2 AND state=2",params![a,generation])?;Ok(())
                    }).await?;
                }
            }
            failed.map_or(Ok(()),Err)
        }).await.map_err(|_|unavailable())?
    }
}

/// Download into owned scratch, verify the entire object, then let the caller
/// publish under the epoch barrier. Existing local bytes are never trusted.
async fn download(root: Arc<crate::DataRoot>,work: Arc<BackupWork>,s3: &S3,namespace: &str,id: &str,object: &Object,mut file: Option<File>) -> Result<Option<File>> {
    let mut offset=0;let mut ordinal=0;let mut hash=Sha256::new();
    while offset<object.bytes {
        let n=(object.bytes-offset).min(CHUNK_BYTES);
        let bytes=s3.get(&key(namespace,id,object,ordinal)?,n).await?;hash.update(&bytes);
        if let Some(mut target)=file.take() {
            file=Some(disk(root.clone(),work.clone(),move |_| {target.write_all(&bytes)?;Ok(target)}).await?);
        }
        offset+=n;ordinal+=1;
    }
    if hash.finalize().as_slice()!=object.digest.as_slice() {return Err(unavailable());}
    disk(root,work,move |_| {
        if let Some(target)=file.as_mut() {target.sync_all()?;target.seek(SeekFrom::Start(0))?;}
        Ok(file)
    }).await
}
/// Collection scratch reservations survive preparation. Each media
/// blob is already durably adopted into its indexed canonical name; BackupWork
/// keeps maintenance out until the final intent or failed preparation settles.
pub(super) struct RemoteMaterialization {
    pub(super) collection: Option<RestoreCollection>,
}
impl Service {
    pub(super) async fn materialize_remote(&self,id: String,point: String,epoch: i64,work: Arc<BackupWork>) -> Result<RemoteMaterialization> {
        let root=self.metadata.owner();let budget=self.temp.clone();
        #[cfg(feature="test-hooks")]
        let hooks=self.hooks.clone();
        tokio::spawn(async move {
            let a=id.clone();let p=point.clone();let manifest_budget=budget.clone();
            let plan=disk(root.clone(),work.clone(),move |r| {
                let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                if !catalog::remote(&c,&a,&p)? {return Ok(None);}
                let bytes:i64=c.query_row("SELECT coalesce(sum(4*length(CAST(name AS BLOB))+2048),0) FROM backup_media WHERE account_id=?1 AND backup_id=?2",params![a,p],|r|r.get(0))?;
                let refs:i64=c.query_row("SELECT count(*) FROM remote_refs WHERE account_id=?1 AND backup_id=?2",params![a,p],|r|r.get(0))?;
                let bytes=u64::try_from(bytes).ok().and_then(|b|b.checked_add(u64::try_from(refs).ok()?.checked_mul(2048)?)).and_then(|b|b.checked_add(4096)).ok_or_else(unavailable)?;
                let hold=manifest_budget.reserve(bytes)?;
                let objects=catalog::objects(&c,&a,&p)?;
                let (d,n)=catalog::destination(&c)?.ok_or_else(unavailable)?;
                let media=store::media(&c,&a,Some(&p))?;
                Ok(Some((objects,d,n,media,hold)))
            }).await?;
            let mut materialized=RemoteMaterialization {collection:None};
            let Some((objects,destination,namespace,media,manifest_hold))=plan else {return Ok(materialized);};
            // Declare the maps after their reservation so errors drop them first.
            let manifest_hold=manifest_hold;
            let (objects,media)=(objects,media);
            let s3=S3::new(destination)?;
            for object in objects {
                let a=id.clone();let o=object.clone();
                let content=media.values().find(|c|c.blob==o.identity).cloned();
                // Verify native bytes outside publication. Keep the descriptor
                // to bind reuse or replacement to this exact owned inode.
                let (existing,old)=if o.kind=="media" {
                    let content=content.clone().ok_or_else(unavailable)?;
                    disk(root.clone(),work.clone(),move |r| {
                        let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                        let Some(mut file)=at::optional_file(&r.media_directory(&a)?,&o.identity)? else {
                            if catalog::media_local_required(&c,&a,&o.identity)? || !catalog::media_offloaded(&c,&a,&o.identity)? {return Err(unavailable());}
                            return Ok((false,None));
                        };
                        let verified=blobs::verify(&mut file,&content).is_ok();
                        if !verified && !catalog::media_optional(&c,&a,&o.identity)? {return Err(unavailable());}
                        Ok((verified,Some(file)))
                    }).await?
                } else {(false,None)};
                if existing {
                    let _chunk_hold=budget.reserve(object.bytes.min(CHUNK_BYTES))?;
                    download(root.clone(),work.clone(),&s3,&namespace,&id,&object,None).await?;
                    let a=id.clone();let p=point.clone();let o=object.clone();
                    let gate=work.gate.clone();let guard=gate.enter().await;
                    disk(root.clone(),work.clone(),move |r| {
                        let _publication=(gate,guard);
                        let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                        catalog::require_object(&c,&a,&p,&o)?;
                        let directory=r.media_directory(&a)?;
                        let current=at::open(&directory,&o.identity,false,false)?;
                        if at::identity(&current)?!=at::identity(&old.ok_or_else(unavailable)?)? {return Err(unavailable());}
                        directory.sync_all()?;
                        Ok(())
                    }).await?;
                    continue;
                }
                if object.kind=="collection" {
                    let hold=budget.reserve(object.bytes.checked_add(4096).ok_or_else(unavailable)?)?;
                    let _chunk_hold=budget.reserve(object.bytes.min(CHUNK_BYTES))?;
                    let a=id.clone();let w=work.clone();
                    let stage=disk(root.clone(),work.clone(),move |r| {
                        let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                        Ok(RestoreCollection {
                            generation:Candidate {value:r.stage_collection(&a)?,_work:w},
                            reservations:vec![hold],
                        })
                    }).await?;
                    let file=download(root.clone(),work.clone(),&s3,&namespace,&id,&object,Some(stage.writer()?)).await?.ok_or_else(unavailable)?;
                    let stage=disk(root.clone(),work.clone(),move |_| {
                        let _file=file;
                        schema::validate(&schema::open_upload(&stage.path)?)?;
                        stage.durable()?;
                        Ok(stage)
                    }).await?;
                    materialized.collection=Some(stage);
                    continue;
                }
                // One file plus the fixed transfer buffer, independent of the
                // aggregate history size. Release only after adoption/cleanup.
                let hold=budget.reserve(object.bytes.checked_add(4096).ok_or_else(unavailable)?)?;
                let chunk_hold=budget.reserve(object.bytes.min(CHUNK_BYTES))?;
                let a=id.clone();let w=work.clone();
                let stage=disk(root.clone(),work.clone(),move |r| {
                    let c=crate::storage::open(r.database(),false)?;eligible(&c,&a,epoch)?;
                    Ok(Candidate {value:r.stage_remote_media(&a)?,_work:w})
                }).await?;
                let file=download(root.clone(),work.clone(),&s3,&namespace,&id,&object,Some(stage.file()?)).await?.ok_or_else(unavailable)?;
                // Verify both native digests outside publication.
                let checked_content=content.clone();
                let stage=disk(root.clone(),work.clone(),move |_| {
                    let mut file=file;
                    blobs::verify(&mut file,&checked_content.ok_or_else(unavailable)?)?;
                    Ok(stage)
                }).await?;
                {
                    #[cfg(feature="test-hooks")]
                    hooks.hit("backup_remote_media_before_adoption").await;
                    let a=id.clone();let p=point.clone();let o=object;
                    let content=content.ok_or_else(unavailable)?;
                    let gate=work.gate.clone();let guard=gate.enter().await;
                    disk(root.clone(),work.clone(),move |r| {
                        let _publication=(gate,guard);
                        // Drop stage before its reservation on every error, and
                        // drop any armed install guard before publication ends.
                        let resources=(stage,hold,chunk_hold);
                        let mut c=crate::storage::open(r.database(),false)?;
                        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                        eligible(&tx,&a,epoch)?;
                        catalog::require_object(&tx,&a,&p,&o)?;
                        if !tx.prepare("SELECT 1 FROM media_blobs m JOIN backup_media b USING(account_id,blob) WHERE m.account_id=?1 AND b.backup_id=?2 AND m.blob=?3 AND m.size=?4 AND m.sha1=?5 AND m.sha256=?6")?
                            .exists(params![a,p,content.blob,content.size as i64,content.sha1,content.sha256])? {return Err(unavailable());}
                        if !catalog::media_optional(&tx,&a,&o.identity)? {return Err(unavailable());}
                        let directory=r.media_directory(&a)?;
                        let current=at::optional_file(&directory,&o.identity)?;
                        match (&old,&current) {
                            (Some(old),Some(current)) if at::identity(old)?==at::identity(current)?=>{},
                            (None,None) if catalog::media_offloaded(&tx,&a,&o.identity)?=>{},
                            _=>return Err(unavailable()),
                        }
                        // Persist permission to be absent before removing a
                        // corrupt redundant copy, even if the rename later fails.
                        tx.execute("INSERT OR IGNORE INTO remote_media_offloads VALUES(?1,?2)",params![a,o.identity])?;
                        tx.commit()?;
                        if current.is_some() {at::unlink(&directory,&o.identity)?;}
                        let mut cleanup=r.remote_media_install(&a,&resources.0,&o.identity)?.ok_or_else(unavailable)?;
                        r.install_remote_media(&a,&resources.0,&o.identity)?;
                        cleanup.retain(); // Durable indexed adoption, still under publication.
                        drop(resources);
                        Ok(())
                    }).await?;
                }
            }
            drop(media);
            drop(manifest_hold);
            Ok(materialized)
        }).await.map_err(|_|unavailable())?
    }
}
