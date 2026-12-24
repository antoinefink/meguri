// SPDX-License-Identifier: MIT
//! The ledger outlives account deletion. Planned objects exist before the first
//! PUT; only verified objects can be referenced by a published remote point.
use crate::{DataRoot, Result, Error};
use super::s3::Destination;
use rusqlite::{Connection, OptionalExtension, params};
pub(crate) const MIGRATION: &str = "
CREATE TABLE backup_destination (
 singleton INTEGER PRIMARY KEY CHECK(singleton=1), endpoint TEXT NOT NULL,
 bucket TEXT NOT NULL, region TEXT NOT NULL, access_key_id TEXT NOT NULL,
 secret_access_key TEXT NOT NULL, namespace TEXT NOT NULL
);
CREATE TRIGGER backup_destination_immutable_update BEFORE UPDATE ON backup_destination BEGIN SELECT RAISE(ABORT,'permanent destination'); END;
CREATE TRIGGER backup_destination_immutable_delete BEFORE DELETE ON backup_destination BEGIN SELECT RAISE(ABORT,'permanent destination'); END;
CREATE TABLE remote_objects (
 account_id TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('collection','media')),
 identity TEXT NOT NULL, generation TEXT NOT NULL, size INTEGER NOT NULL CHECK(size>0),
 sha256 BLOB NOT NULL CHECK(length(sha256)=32), state INTEGER NOT NULL CHECK(state IN (0,1,2)),
 attempted_chunks INTEGER NOT NULL DEFAULT 0 CHECK(attempted_chunks>=0),
 put_admitted_at INTEGER NOT NULL DEFAULT 0 CHECK(put_admitted_at>=0),
 deleted_chunks INTEGER NOT NULL DEFAULT 0 CHECK(deleted_chunks>=0 AND deleted_chunks<=attempted_chunks),
 gc_attempts INTEGER NOT NULL DEFAULT 0 CHECK(typeof(gc_attempts)='integer' AND gc_attempts>=0),
 PRIMARY KEY(account_id,generation)
) WITHOUT ROWID;
CREATE INDEX remote_object_identity ON remote_objects(account_id,kind,identity,state);
CREATE UNIQUE INDEX remote_verified_identity ON remote_objects(account_id,kind,identity) WHERE state=1;
CREATE TABLE remote_points (
 account_id TEXT NOT NULL, backup_id TEXT NOT NULL,
 PRIMARY KEY(account_id,backup_id),
 FOREIGN KEY(account_id,backup_id) REFERENCES backup_points(account_id,id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE remote_refs (
 account_id TEXT NOT NULL, backup_id TEXT NOT NULL, generation TEXT NOT NULL,
 PRIMARY KEY(account_id,backup_id,generation),
 FOREIGN KEY(account_id,backup_id) REFERENCES remote_points(account_id,backup_id) ON DELETE CASCADE,
 FOREIGN KEY(account_id,generation) REFERENCES remote_objects(account_id,generation)
) WITHOUT ROWID;
CREATE INDEX remote_refs_generation ON remote_refs(account_id,generation);
CREATE TABLE remote_migration_attempts (
 account_id TEXT NOT NULL, backup_id TEXT NOT NULL,
 attempts INTEGER NOT NULL CHECK(typeof(attempts)='integer' AND attempts>0),
 PRIMARY KEY(account_id,backup_id),
 FOREIGN KEY(account_id,backup_id) REFERENCES backup_points(account_id,id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE remote_media_offloads (
 account_id TEXT NOT NULL, blob TEXT NOT NULL,
 PRIMARY KEY(account_id,blob),
 FOREIGN KEY(account_id,blob) REFERENCES media_blobs(account_id,blob) ON DELETE CASCADE
) WITHOUT ROWID;
PRAGMA user_version=8;
";
pub(crate) fn supported(c: &Connection) -> Result<bool> {Ok(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0))?>=8)}
pub(crate) fn configured(c: &Connection) -> Result<bool> {Ok(supported(c)? && c.prepare("SELECT 1 FROM backup_destination")?.exists([])?)}
pub(crate) fn destination(c: &Connection) -> Result<Option<(Destination,String)>> {
    if !supported(c)? {return Ok(None);}
    Ok(c.query_row("SELECT endpoint,bucket,region,access_key_id,secret_access_key,namespace FROM backup_destination",[],|r|Ok((Destination {endpoint:r.get(0)?,bucket:r.get(1)?,region:r.get(2)?,access_key_id:r.get(3)?,secret_access_key:r.get(4)?},r.get(5)?))).optional()?)
}
#[derive(Clone)]
pub(crate) struct Object {pub generation:String,pub kind:String,pub identity:String,pub bytes:u64,pub digest:Vec<u8>}
pub(crate) fn decode(r: &rusqlite::Row<'_>) -> rusqlite::Result<Object> {
    let n:i64=r.get(3)?;
    if n<=0 {return Err(rusqlite::Error::IntegralValueOutOfRange(3,n));}
    Ok(Object {generation:r.get(0)?,kind:r.get(1)?,identity:r.get(2)?,bytes:n as u64,digest:r.get(4)?})
}
pub(crate) fn remote(c: &Connection,id: &str,point: &str) -> Result<bool> {
    Ok(supported(c)? && c.prepare("SELECT 1 FROM remote_points WHERE account_id=?1 AND backup_id=?2")?.exists(params![id,point])?)
}
pub(crate) fn objects(c: &Connection,id: &str,point: &str) -> Result<Vec<Object>> {
    let mut q=c.prepare("SELECT o.generation,o.kind,o.identity,o.size,o.sha256 FROM remote_objects o JOIN remote_refs r USING(account_id,generation) WHERE r.account_id=?1 AND r.backup_id=?2 AND o.state=1 ORDER BY o.kind,o.identity")?;
    Ok(q.query_map(params![id,point],decode)?.collect::<rusqlite::Result<Vec<_>>>()?)
}
pub(crate) fn publish(c: &Connection,id: &str,point: &str,objects: &[Object]) -> Result<()> {
    c.execute("INSERT INTO remote_points VALUES(?1,?2)",params![id,point])?;
    for o in objects {
        if !c.prepare("SELECT 1 FROM remote_objects WHERE account_id=?1 AND generation=?2 AND state=1")?.exists(params![id,o.generation])? {return Err(Error::new("storage_unavailable"));}
        c.execute("INSERT INTO remote_refs VALUES(?1,?2,?3)",params![id,point,o.generation])?;
    }
    Ok(())
}
/// Live names, local points and selected restore intents require native bytes.
pub(crate) fn media_local_required(c: &Connection,id: &str,blob: &str) -> Result<bool> {
    if !supported(c)? {return Ok(true);}
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM media_names WHERE account_id=?1 AND blob=?2)
        OR EXISTS(SELECT 1 FROM backup_restores r JOIN backup_media b ON b.account_id=r.account_id AND b.backup_id=r.backup_id WHERE r.account_id=?1 AND b.blob=?2)
        OR EXISTS(SELECT 1 FROM backup_media b WHERE account_id=?1 AND blob=?2 AND NOT EXISTS(SELECT 1 FROM remote_points p WHERE p.account_id=b.account_id AND p.backup_id=b.backup_id))",params![id,blob],|r|r.get(0))?)
}
/// Reclaim only a verified media object referenced by a committed remote point.
/// Both online cleanup and offline recovery retain the native manifest row.
pub(crate) fn media_reclaimable(c: &Connection,id: &str,blob: &str) -> Result<bool> {
    if !supported(c)? || media_local_required(c,id,blob)? {return Ok(false);}
    Ok(c.prepare("SELECT 1 FROM remote_objects o
        JOIN remote_refs r USING(account_id,generation)
        JOIN remote_points p USING(account_id,backup_id)
        JOIN backup_media b ON b.account_id=p.account_id AND b.backup_id=p.backup_id AND b.blob=o.identity
        JOIN media_blobs m ON m.account_id=o.account_id AND m.blob=o.identity
        WHERE o.account_id=?1 AND o.kind='media' AND o.identity=?2 AND o.state=1 AND o.size=m.size AND o.sha256=m.sha256")?.exists(params![id,blob])?)
}
/// Exclusive startup has no publishers. Compute the same eligibility as
/// media_reclaimable once per account, without planning/scanning live names for
/// each file. No destination credentials or network availability are involved.
pub(crate) fn startup_reclaimable(c: &Connection,id: &str) -> Result<std::collections::BTreeSet<String>> {
    use std::collections::BTreeSet;
    if !supported(c)? || !c.prepare("SELECT 1 FROM remote_points WHERE account_id=?1")?.exists([id])? {
        return Ok(BTreeSet::new());
    }
    let mut q=c.prepare("SELECT blob FROM media_names WHERE account_id=?1 AND blob IS NOT NULL
        UNION SELECT b.blob FROM backup_restores r JOIN backup_media b ON b.account_id=r.account_id AND b.backup_id=r.backup_id WHERE r.account_id=?1
        UNION SELECT b.blob FROM backup_media b WHERE b.account_id=?1 AND NOT EXISTS(SELECT 1 FROM remote_points p WHERE p.account_id=b.account_id AND p.backup_id=b.backup_id)")?;
    let required=q.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
    let mut q=c.prepare("SELECT DISTINCT b.blob FROM backup_media b
        JOIN remote_points p ON p.account_id=b.account_id AND p.backup_id=b.backup_id
        JOIN media_blobs m ON m.account_id=b.account_id AND m.blob=b.blob
        JOIN remote_objects o ON o.account_id=m.account_id AND o.identity=m.blob AND o.kind='media' AND o.state=1 AND o.size=m.size AND o.sha256=m.sha256
        JOIN remote_refs r ON r.account_id=p.account_id AND r.backup_id=p.backup_id AND r.generation=o.generation
        WHERE b.account_id=?1")?;
    let candidates=q.query_map([id],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
    Ok(candidates.difference(&required).cloned().collect())
}
/// Missing historical files are permitted only after cleanup recorded their
/// verified offload. This marker outlives remote retention and GC.
pub(crate) fn media_offloaded(c: &Connection,id: &str,blob: &str) -> Result<bool> {
    Ok(supported(c)? && c.prepare("SELECT 1 FROM remote_media_offloads WHERE account_id=?1 AND blob=?2")?.exists(params![id,blob])?)
}
/// Remote authority or a prior offload permits tolerating a damaged local copy.
/// Early reclamation still requires a current verified remote reference.
pub(crate) fn media_optional(c: &Connection,id: &str,blob: &str) -> Result<bool> {
    Ok(!media_local_required(c,id,blob)? && (media_offloaded(c,id,blob)? || media_reclaimable(c,id,blob)?))
}
pub(crate) fn require_object(c: &Connection,id: &str,point: &str,o: &Object) -> Result<()> {
    if !c.prepare("SELECT 1 FROM remote_objects o JOIN remote_refs r USING(account_id,generation) JOIN remote_points p USING(account_id,backup_id)
        WHERE r.account_id=?1 AND r.backup_id=?2 AND o.generation=?3 AND o.kind=?4 AND o.identity=?5 AND o.size=?6 AND o.sha256=?7 AND o.state=1")?
        .exists(params![id,point,o.generation,o.kind,o.identity,o.bytes as i64,o.digest])? {return Err(Error::new("storage_unavailable"));}
    Ok(())
}
pub(crate) fn require_publication(c: &Connection,objects: Option<&[Object]>) -> Result<()> {
    if configured(c)? && objects.is_none() {return Err(Error::new("busy"));}
    Ok(())
}
pub(crate) fn validate(c: &Connection) -> Result<()> {
    if !supported(c)? {return Ok(());}
    if c.prepare("SELECT 1 WHERE (SELECT count(*) FROM backup_destination)>1 OR EXISTS(SELECT 1 FROM backup_destination WHERE singleton<>1) OR (EXISTS(SELECT 1 FROM remote_objects) AND NOT EXISTS(SELECT 1 FROM backup_destination))")?.exists([])? {return Err(Error::new("storage_unavailable"));}
    if let Some((d,n))=destination(c)? {d.validate().map_err(|_|Error::new("storage_unavailable"))?;crate::crypto::bearer(&n)?;}
    if c.prepare("SELECT 1 FROM remote_points p WHERE NOT EXISTS(SELECT 1 FROM backup_destination)
        OR NOT EXISTS(SELECT 1 FROM backup_points b JOIN remote_refs r ON r.account_id=b.account_id AND r.backup_id=b.id JOIN remote_objects o ON o.account_id=r.account_id AND o.generation=r.generation WHERE b.account_id=p.account_id AND b.id=p.backup_id AND o.kind='collection' AND o.identity=b.payload AND o.size=b.size AND o.sha256=b.sha256 AND o.state=1)
        OR EXISTS(SELECT 1 FROM backup_media b WHERE b.account_id=p.account_id AND b.backup_id=p.backup_id AND NOT EXISTS(SELECT 1 FROM remote_refs r JOIN remote_objects o USING(account_id,generation) JOIN media_blobs m ON m.account_id=o.account_id AND m.blob=o.identity WHERE r.account_id=b.account_id AND r.backup_id=b.backup_id AND o.kind='media' AND o.identity=b.blob AND o.size=m.size AND o.sha256=m.sha256 AND o.state=1))")?.exists([])? {return Err(Error::new("storage_unavailable"));}
    if c.prepare("SELECT 1 FROM remote_refs r JOIN remote_objects o USING(account_id,generation) JOIN backup_points p ON p.account_id=r.account_id AND p.id=r.backup_id WHERE o.state<>1 OR (o.kind='collection' AND (o.identity<>p.payload OR o.size<>p.size OR o.sha256<>p.sha256)) OR (o.kind='media' AND NOT EXISTS(SELECT 1 FROM backup_media b WHERE b.account_id=r.account_id AND b.backup_id=r.backup_id AND b.blob=o.identity))")?.exists([])? {return Err(Error::new("storage_unavailable"));}
    if c.prepare("SELECT 1 FROM remote_objects WHERE typeof(gc_attempts)<>'integer' OR gc_attempts<0")?.exists([])? {return Err(Error::new("storage_unavailable"));}
    let mut q=c.prepare("SELECT account_id,generation,kind,identity,size,sha256,state,deleted_chunks,attempted_chunks,put_admitted_at FROM remote_objects")?;
    let mut rows=q.query([])?;
    while let Some(r)=rows.next()? {
        let id:String=r.get(0)?;let generation:String=r.get(1)?;let kind:String=r.get(2)?;let identity:String=r.get(3)?;
        crate::crypto::bearer(&id)?;crate::crypto::bearer(&generation)?;
        if !(kind=="collection" && crate::storage::backups::payload_name(&identity) || kind=="media" && crate::media::blobs::generated(&identity,"blob-"))
            || r.get::<_,i64>(4)?<=0 || r.get::<_,Vec<u8>>(5)?.len()!=32 || !matches!(r.get::<_,i64>(6)?,0..=2) {return Err(Error::new("storage_unavailable"));}
        let digest:Vec<u8>=r.get(5)?;
        if kind=="collection" && identity!=super::s3::hex(&digest) {return Err(Error::new("storage_unavailable"));}
        let deleted:i64=r.get(7)?;
        let chunks=(r.get::<_,i64>(4)? as u64).div_ceil(super::s3::CHUNK_BYTES);
        let attempted:i64=r.get(8)?;let admitted:i64=r.get(9)?;
        if deleted<0 || attempted<deleted || attempted as u64>chunks || admitted<0
            || r.get::<_,i64>(6)?!=2 && deleted!=0
            || r.get::<_,i64>(6)?==1 && attempted as u64!=chunks {return Err(Error::new("storage_unavailable"));}
    }
    Ok(())
}
impl DataRoot {
    pub(crate) fn upgrade_backup_storage(&self) -> Result<()> {
        let mut c=crate::storage::open(self.database(),false)?;
        let version:i64=c.pragma_query_value(None,"user_version",|r|r.get(0))?;
        if matches!(version,8|9) {return Ok(());}
        if version!=7 {return Err(Error::new("storage_unavailable"));}
        let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(MIGRATION)?;tx.commit()?;self.check_initialized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_eligibility_preserves_all_local_requirements_and_account_scope() {
        use std::collections::BTreeSet;
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        root.upgrade_media().unwrap();root.upgrade_deletions().unwrap();root.upgrade_oauth().unwrap();
        root.upgrade_resets().unwrap();root.upgrade_backups().unwrap();root.upgrade_media_retention().unwrap();
        root.upgrade_backup_storage().unwrap();
        let c=crate::storage::open(root.database(),false).unwrap();
        let a=crate::crypto::random_token().unwrap();let b=crate::crypto::random_token().unwrap();
        // This is an eligibility-only stopped SQL fixture. Deliberately include
        // incomplete/mismatched remote objects to prove they cannot reclaim.
        for id in [&a,&b] {
            c.execute("INSERT INTO accounts(id,username,role,provisioning_state,enabled,password_phc,password_revision,generation) VALUES(?1,?1,'member','ready',1,'unused',1,1)",[id]).unwrap();
        }
        let remote=crate::crypto::random_token().unwrap();
        let local=crate::crypto::random_token().unwrap();
        let restore=crate::crypto::random_token().unwrap();
        let unrelated=crate::crypto::random_token().unwrap();
        for point in [&remote,&local,&restore,&unrelated] {
            c.execute("INSERT INTO backup_points VALUES(?1,?2,1,'daily','synthetic',1,?3,0)",params![a,point,vec![0u8;32]]).unwrap();
        }
        for point in [&remote,&restore,&unrelated] {
            c.execute("INSERT INTO remote_points VALUES(?1,?2)",params![a,point]).unwrap();
        }
        c.execute("INSERT INTO backup_restores VALUES(?1,?2,?3,1)",params![a,restore,crate::crypto::random_token().unwrap()]).unwrap();
        let cases=["remote","live","restore","local","offload","unverified","size","digest","unreferenced","wrong_point"];
        let mut blobs=Vec::new();
        for (index,case) in cases.iter().enumerate() {
            let blob=format!("blob-{}",crate::crypto::random_token().unwrap());
            for id in [&a,&b] {
                c.execute("INSERT INTO media_blobs(account_id,blob,size,sha1,sha256) VALUES(?1,?2,1,?3,?4)",params![id,blob,"0".repeat(40),vec![0u8;32]]).unwrap();
            }
            c.execute("INSERT INTO backup_media VALUES(?1,?2,?3,?4)",params![a,remote,case,blob]).unwrap();
            match *case {
                "live"=>{c.execute("INSERT INTO media_names VALUES(?1,'live',1,?2)",params![a,blob]).unwrap();}
                "restore"|"local"=>{c.execute("INSERT INTO backup_media VALUES(?1,?2,?3,?4)",params![a,if *case=="restore" {&restore} else {&local},case,blob]).unwrap();}
                "offload"=>{c.execute("INSERT INTO remote_media_offloads VALUES(?1,?2)",params![a,blob]).unwrap();}
                _=>{}
            }
            if *case!="offload" {
                let generation=crate::crypto::random_token().unwrap();
                c.execute("INSERT INTO remote_objects(account_id,kind,identity,generation,size,sha256,state,attempted_chunks) VALUES(?1,'media',?2,?3,?4,?5,?6,1)",params![a,blob,generation,if *case=="size" {2} else {1},vec![if *case=="digest" {1u8} else {0u8};32],if *case=="unverified" {0} else {1}]).unwrap();
                if *case!="unreferenced" {
                    c.execute("INSERT INTO remote_refs VALUES(?1,?2,?3)",params![a,if *case=="wrong_point" {&unrelated} else {&remote},generation]).unwrap();
                }
            }
            assert_eq!(media_reclaimable(&c,&a,&blob).unwrap(),index==0,"{case}");
            assert!(!media_reclaimable(&c,&b,&blob).unwrap(),"other account: {case}");
            blobs.push(blob);
        }
        assert_eq!(startup_reclaimable(&c,&a).unwrap(),BTreeSet::from([blobs[0].clone()]));
        assert!(startup_reclaimable(&c,&b).unwrap().is_empty(),"no remote points in other account");
        c.execute("INSERT INTO backup_points VALUES(?1,?2,1,'daily','synthetic',1,?3,0)",params![b,remote,vec![0u8;32]]).unwrap();
        c.execute("INSERT INTO remote_points VALUES(?1,?2)",params![b,remote]).unwrap();
        c.execute("INSERT INTO backup_media VALUES(?1,?2,'remote',?3)",params![b,remote,blobs[0]]).unwrap();
        assert!(startup_reclaimable(&c,&b).unwrap().is_empty(),"remote point without other account's verified reference");
        assert_eq!(startup_reclaimable(&c,&a).unwrap(),BTreeSet::from([blobs[0].clone()]));
    }
    #[test]
    fn v8_gc_attempts_default_and_validation_reject_noninteger_or_negative_counts() {
        let temp=tempfile::tempdir().unwrap();
        let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        root.upgrade_media().unwrap();root.upgrade_deletions().unwrap();root.upgrade_oauth().unwrap();
        root.upgrade_resets().unwrap();root.upgrade_backups().unwrap();root.upgrade_media_retention().unwrap();
        root.upgrade_backup_storage().unwrap();
        let c=crate::storage::open(root.database(),false).unwrap();
        let account=crate::crypto::random_token().unwrap();let generation=crate::crypto::random_token().unwrap();
        c.execute("INSERT INTO backup_destination VALUES(1,'https://objects.example.test','synthetic-bucket','auto','synthetic-key','synthetic-secret',?1)",[crate::crypto::random_token().unwrap()]).unwrap();
        c.execute("INSERT INTO remote_objects(account_id,kind,identity,generation,size,sha256,state) VALUES(?1,'media',?2,?3,1,?4,2)",params![account,format!("blob-{generation}"),generation,vec![0u8;32]]).unwrap();
        assert_eq!(c.query_row("SELECT gc_attempts FROM remote_objects",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        validate(&c).unwrap();
        c.pragma_update(None,"ignore_check_constraints",true).unwrap();
        for value in ["-1","0.5","'invalid'"] {
            c.execute_batch(&format!("UPDATE remote_objects SET gc_attempts={value}")).unwrap();
            assert!(validate(&c).is_err());
        }
        c.execute("UPDATE remote_objects SET gc_attempts=3",[]).unwrap();
        validate(&c).unwrap();
        assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),8);
    }
    #[tokio::test]
    async fn all_existing_root_versions_open_and_upgrade_without_network() {
        for version in 1..=9 {
            let temp=tempfile::tempdir().unwrap();
            let mut root=DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
            if version>=2 {root.upgrade_media().unwrap();}
            if version>=3 {root.upgrade_deletions().unwrap();}
            if version>=4 {root.upgrade_oauth().unwrap();}
            if version>=5 {root.upgrade_resets().unwrap();}
            if version>=6 {root.upgrade_backups().unwrap();}
            if version>=7 {root.upgrade_media_retention().unwrap();}
            if version>=8 {root.upgrade_backup_storage().unwrap();}
            if version>=9 {root.upgrade_passkeys().unwrap();}
            let service=crate::Service::open(root,crate::Config::new("https://example.test","127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
            let current=service.metadata.run(|c|Ok(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0))?)).await.unwrap();
            assert_eq!(current,9);
        }
    }
}
