// SPDX-License-Identifier: MIT
pub(crate) mod catalog;
pub(crate) mod s3;
pub use s3::Destination;
use crate::{accounts::{Service, BrowserAuthority, admission, check_admin}, Error, Result};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Serialize)]
pub struct Status {
    pub previous_storage: &'static str,
    pub current_storage: &'static str,
    pub destination: Option<PublicDestination>,
    pub remaining_local_points: i64,
    pub remote_points: i64,
}
#[derive(Serialize)]
pub struct PublicDestination { endpoint: String, bucket: String, region: String }
impl Service {
    pub async fn backup_storage(&self, authority: BrowserAuthority) -> Result<Status> {
        self.metadata.run(move |c| {
            let tx=c.transaction()?;
            admission(&tx)?; check_admin(&tx,&authority,"authentication_failed")?;
            let destination=tx.query_row("SELECT endpoint,bucket,region FROM backup_destination WHERE singleton=1",[],|r|Ok(PublicDestination {endpoint:r.get(0)?,bucket:r.get(1)?,region:r.get(2)?})).optional()?;
            let remote_points=tx.query_row("SELECT count(*) FROM remote_points",[],|r|r.get(0))?;
            let remaining_local_points=tx.query_row("SELECT count(*) FROM backup_points p WHERE NOT EXISTS(SELECT 1 FROM remote_points r WHERE r.account_id=p.account_id AND r.backup_id=p.id)",[],|r|r.get(0))?;
            Ok(Status {previous_storage:"disk",current_storage:if destination.is_some(){"s3"}else{"disk"},destination,remaining_local_points,remote_points})
        }).await
    }
    pub async fn save_backup_storage(&self, authority: BrowserAuthority, destination: Destination) -> Result<Status> {
        // Authorization precedes any observable save-mutex state.
        let actor=authority.clone();
        self.metadata.run(move |c| {
            admission(c)?;check_admin(c,&actor,"authentication_failed")?;Ok(())
        }).await?;
        let _save=self.backup_destination_save.try_lock().map_err(|_|Error::new("busy"))?;
        // Recheck after acquiring the mutex: a previous winner may have saved
        // while this request was authorizing. No second probe may follow it.
        let actor=authority.clone();
        self.metadata.run(move |c| {
            admission(c)?; check_admin(c,&actor,"authentication_failed")?;
            if catalog::configured(c)? {return Err(Error::new("backup_storage_permanent"));} Ok(())
        }).await?;
        destination.validate()?;
        let namespace=crate::crypto::random_token()?;
        s3::S3::new(destination.clone())?.probe(&namespace).await?;
        self.pause("backup_storage_before_commit").await;
        let actor=authority.clone();
        self.metadata.run(move |c| {
            let tx=c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            admission(&tx)?; check_admin(&tx,&actor,"stale_authority")?;
            if catalog::configured(&tx)? {return Err(Error::new("backup_storage_permanent"));}
            tx.execute("INSERT INTO backup_destination VALUES(1,?1,?2,?3,?4,?5,?6)",params![destination.endpoint,destination.bucket,destination.region,destination.access_key_id,destination.secret_access_key,namespace])?;
            tx.commit()?; Ok(())
        }).await?;
        self.backup_storage(authority).await
    }
}
