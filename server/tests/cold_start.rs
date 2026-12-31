// SPDX-License-Identifier: MIT
//! Portable baseline fixture: copy this file unchanged to BASE and add only
//! `pub mod cold_start;` to tests/main.rs. No test hooks or new implementation
//! APIs are required. Run cold_start::v8_cold_start_generated_media with
//! --nocapture; only Service::open is timed, never setup or result validation.
use meguri_sync_server::{Config, DataRoot, Service, crypto};
use rusqlite::{Connection, params};
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::{fs, io::Write, os::unix::fs::{OpenOptionsExt, PermissionsExt}, path::PathBuf, time::Instant};

const PASSWORD: &str = "generated startup fixture password";

fn config() -> Config {
    Config::new("https://startup.example.test", "127.0.0.1:0".parse().unwrap()).unwrap()
}
fn private_file(path: &std::path::Path, bytes: &[u8]) {
    let mut file=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(path).unwrap();
    file.write_all(bytes).unwrap();
}
struct Blob {
    account: String,
    name: String,
    blob: String,
    bytes: Vec<u8>,
}
struct Fixture {
    _temp: tempfile::TempDir,
    path: PathBuf,
    accounts: [String;2],
    blobs: Vec<Blob>,
}
impl Fixture {
    fn database(&self) -> PathBuf { self.path.join("state/accounts.sqlite") }
    fn media(&self, account: &str) -> PathBuf { self.path.join("state/accounts").join(account).join("media") }
    fn file(&self, blob: &Blob) -> PathBuf { self.media(&blob.account).join(&blob.blob) }
    fn root(&self) -> DataRoot { DataRoot::acquire(&self.path, false).unwrap() }

    async fn new(per_account: usize) -> Self {
        let temp=tempfile::tempdir().unwrap();
        let path=temp.path().join("owner");
        let mut root=DataRoot::acquire(&path,true).unwrap();
        root.init().unwrap();
        let token=fs::read_to_string(root.setup_file()).unwrap();
        let service=Service::open(root,config()).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();
        // Real provisioning creates valid capabilities, proofs and stores.
        let admin=service.claim(ip,"setup",token.trim().into(),"startup.admin",PASSWORD.into()).await.unwrap();
        let (_,session)=service.browser_login(ip,"startup.admin",PASSWORD.into()).await.unwrap();
        let authority=service.browser_authority(&session).await.unwrap();
        let invite=service.invitation(authority).await.unwrap();
        let token=invite.url.split_once("#token=").unwrap().1.to_owned();
        let member=service.claim(ip,"invite",token,"startup.member",PASSWORD.into()).await.unwrap();
        drop(service);
        let mut fixture=Self {_temp:temp,path,accounts:[admin.id,member.id],blobs:Vec::new()};
        // Populate only disposable stopped stores. One FULL transaction and
        // reused statements avoid thousands of HTTP requests / fsync commits.
        let mut c=Connection::open(fixture.database()).unwrap();
        c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;").unwrap();
        assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),9);
        let tx=c.transaction().unwrap();
        {
            let mut blobs=tx.prepare("INSERT INTO media_blobs(account_id,blob,size,sha1,sha256) VALUES(?1,?2,?3,?4,?5)").unwrap();
            let mut names=tx.prepare("INSERT INTO media_names(account_id,name,usn,blob) VALUES(?1,?2,?3,?4)").unwrap();
            for (account_index,account) in fixture.accounts.iter().enumerate() {
                for index in 0..per_account {
                    let blob=format!("blob-{}",crypto::random_token().unwrap());
                    let name=format!("tiny-{index:04}.bin");
                    let bytes=format!("generated account {account_index} blob {index:04}\n").into_bytes();
                    let hash=Sha1::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
                    let strong=Sha256::digest(&bytes);
                    private_file(&fixture.media(account).join(&blob),&bytes);
                    blobs.execute(params![account,blob,bytes.len() as i64,hash,strong.as_slice()]).unwrap();
                    names.execute(params![account,name,index as i64+1,blob]).unwrap();
                    fixture.blobs.push(Blob {account:account.clone(),name,blob,bytes});
                }
                names.execute(params![account,"deleted.bin",per_account as i64+1,Option::<String>::None]).unwrap();
                tx.execute("UPDATE accounts SET media_usn=?2 WHERE id=?1",params![account,per_account as i64+1]).unwrap();
                fs::File::open(fixture.media(account)).unwrap().sync_all().unwrap();
            }
        }
        tx.commit().unwrap();
        drop(c);
        fixture
    }
    fn assert_media(&self) {
        let c=Connection::open(self.database()).unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM media_blobs",[],|r|r.get::<_,i64>(0)).unwrap(),i64::try_from(self.blobs.len()).unwrap());
        assert_eq!(c.query_row("SELECT count(*) FROM media_names",[],|r|r.get::<_,i64>(0)).unwrap(),i64::try_from(self.blobs.len()+2).unwrap());
        let mut q=c.prepare("SELECT n.blob,b.size FROM media_names n JOIN media_blobs b ON b.account_id=n.account_id AND b.blob=n.blob WHERE n.account_id=?1 AND n.name=?2").unwrap();
        for blob in &self.blobs {
            let (identity,size):(String,i64)=q.query_row(params![blob.account,blob.name],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert_eq!(identity,blob.blob);
            assert_eq!(size,i64::try_from(blob.bytes.len()).unwrap());
            assert_eq!(fs::read(self.file(blob)).unwrap(),blob.bytes);
        }
        for account in &self.accounts {
            let (usn,tombstone):(i64,bool)=c.query_row("SELECT a.media_usn,n.blob IS NULL FROM accounts a JOIN media_names n ON n.account_id=a.id WHERE a.id=?1 AND n.name='deleted.bin'",[account],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert_eq!(usn,i64::try_from(self.blobs.len()/2+1).unwrap());
            assert!(tombstone);
        }
    }
}

#[tokio::test]
async fn v8_cold_start_generated_media() {
    let fixture=Fixture::new(1536).await; // 3,072 distinct files across two accounts.
    let root=fixture.root();
    let mut config=config();
    config.log_level=meguri_sync_server::config::LogLevel::Info;
    let started=Instant::now();
    let service=Service::open(root,config).await.unwrap();
    let elapsed=started.elapsed();
    eprintln!("v8_cold_start_generated_media Service::open elapsed_ms={}",elapsed.as_millis());
    assert!(service.admission_open().await.unwrap());
    fixture.assert_media();
    drop(service);
}

#[tokio::test]
async fn v8_rejects_missing_damaged_or_linked_local_media() {
    let fixture=Fixture::new(2).await;
    let blob=&fixture.blobs[0];
    let path=fixture.file(blob);
    fs::remove_file(&path).unwrap();
    assert!(Service::open(fixture.root(),config()).await.is_err());
    private_file(&path,b"wrong length");
    assert!(Service::open(fixture.root(),config()).await.is_err());
    fs::write(&path,&blob.bytes).unwrap();
    fs::set_permissions(&path,fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Service::open(fixture.root(),config()).await.is_err());
    fs::set_permissions(&path,fs::Permissions::from_mode(0o600)).unwrap();
    let saved=path.with_file_name("saved-original");
    fs::rename(&path,&saved).unwrap();
    std::os::unix::fs::symlink(&saved,&path).unwrap();
    assert!(Service::open(fixture.root(),config()).await.is_err());
    fs::remove_file(&path).unwrap();
    fs::hard_link(&saved,&path).unwrap();
    assert!(Service::open(fixture.root(),config()).await.is_err());
    fs::remove_file(&path).unwrap();
    fs::rename(&saved,&path).unwrap();
    let service=Service::open(fixture.root(),config()).await.unwrap();
    fixture.assert_media();
    drop(service);
}

#[tokio::test]
async fn v8_media_directory_replacement_rejects_pinned_binding() {
    let fixture=Fixture::new(2).await;
    let root=fixture.root();
    root.check_initialized().unwrap(); // Pin both accounts' complete stores.
    let path=fixture.media(&fixture.accounts[1]);
    let saved=path.with_file_name("saved-media");
    fs::rename(&path,&saved).unwrap();
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
    // Even perfect private copies cannot replace the pinned directory identity.
    for blob in fixture.blobs.iter().filter(|b|b.account==fixture.accounts[1]) {
        private_file(&path.join(&blob.blob),&blob.bytes);
    }
    assert!(Service::open(root,config()).await.is_err());
    fs::remove_dir_all(&path).unwrap();
    fs::rename(&saved,&path).unwrap();
    let service=Service::open(fixture.root(),config()).await.unwrap();
    fixture.assert_media();
    drop(service);
}

#[tokio::test]
async fn v8_media_cannot_use_another_accounts_local_file() {
    let fixture=Fixture::new(1).await;
    let source=&fixture.blobs[0];
    let target=&fixture.accounts[1];
    let c=Connection::open(fixture.database()).unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    c.execute("INSERT INTO media_blobs(account_id,blob,size,sha1,sha256) SELECT ?1,blob,size,sha1,sha256 FROM media_blobs WHERE account_id=?2 AND blob=?3",params![target,source.account,source.blob]).unwrap();
    c.execute("UPDATE media_names SET blob=?2 WHERE account_id=?1 AND name=?3",params![target,source.blob,source.name]).unwrap();
    drop(c);
    assert!(fixture.file(source).exists());
    assert!(Service::open(fixture.root(),config()).await.is_err());
    private_file(&fixture.media(target).join(&source.blob),&source.bytes);
    let service=Service::open(fixture.root(),config()).await.unwrap();
    assert_eq!(fs::read(fixture.file(source)).unwrap(),source.bytes);
    drop(service);
}

#[tokio::test]
async fn current_v9_creates_oauth_extensions_with_admission_closed() {
    let fixture=Fixture::new(1).await;
    let stage=fixture.media(&fixture.accounts[0]).join(format!("stage-{}",crypto::random_token().unwrap()));
    private_file(&stage,b"closed admission preserves pending cleanup");
    let c=Connection::open(fixture.database()).unwrap();
    c.execute_batch("DROP TABLE oauth_preview_media; DROP TABLE oauth_management; DROP TABLE oauth_permissions_v2; DROP TABLE oauth_client_documents; UPDATE service_state SET admission_open=0;").unwrap();
    drop(c);
    for _ in 0..2 {
        let service=Service::open(fixture.root(),config()).await.unwrap();
        assert!(!service.admission_open().await.unwrap());
        assert!(stage.exists(),"closed admission never performs media cleanup");
        let c=Connection::open(fixture.database()).unwrap();
        for table in ["oauth_management","oauth_preview_media","oauth_permissions_v2","oauth_client_documents"] {
            assert!(c.prepare("SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1").unwrap().exists([table]).unwrap());
        }
        assert_eq!(c.pragma_query_value::<i64,_>(None,"user_version",|r|r.get(0)).unwrap(),9);
        fixture.assert_media();
        drop(c);
        drop(service);
    }
}
