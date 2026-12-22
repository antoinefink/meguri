// SPDX-License-Identifier: MIT
#![cfg(feature="test-hooks")]
mod support;
use support::*;
use serde_json::{Value,json};
use std::{io::{BufRead,Write},process::{Command,Stdio}};

fn batch(prefix:&str,count:usize)->Vec<u8> {
    let mut zip=zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options=zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut changes=Vec::new();
    for n in 0..count {
        let key=n.to_string();zip.start_file(&key,options).unwrap();
        zip.write_all(format!("{prefix} bytes {n}").as_bytes()).unwrap();
        changes.push((format!("{prefix}-{n}"),key));
    }
    zip.start_file("_meta",options).unwrap();
    zip.write_all(&serde_json::to_vec(&changes).unwrap()).unwrap();
    zip.finish().unwrap().into_inner()
}
fn request(client:&reqwest::Client,base:&str,family:&str,method:&str,key:&str,body:&[u8])->reqwest::RequestBuilder {
    client.post(format!("{base}/{family}/{method}"))
        .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-perf-server","s":"batch"}).to_string())
        .body(zstd::stream::encode_all(body,0).unwrap())
}
async fn decoded(response:reqwest::Response)->Value {
    assert_eq!(response.status(),200);
    serde_json::from_slice(&zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap()).unwrap()
}
fn metadata(database:&std::path::Path,id:&str)->(i64,i64,i64) {
    rusqlite::Connection::open(database).unwrap().query_row(
        "SELECT media_usn,(SELECT count(*) FROM media_names WHERE account_id=?1),(SELECT count(*) FROM media_blobs WHERE account_id=?1) FROM accounts WHERE id=?1",
        [id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap()
}
fn blobs(directory:&std::path::Path)->usize {
    std::fs::read_dir(directory).unwrap().filter(|entry|entry.as_ref().unwrap().file_name().to_str().unwrap().starts_with("blob-")).count()
}

#[tokio::test]
async fn interrupted_upload_between_renames_never_references_a_partial_batch_and_recovers_orphans() {
    for kill in [true,false] {
        let h=Harness::new().await;
        let identity=h.setup().await;let id=identity["id"].as_str().unwrap();
        let login=decoded(request(&h.client,&h.base,"sync","hostKey","",&serde_json::to_vec(&json!({"u":"root.admin","p":PASSWORD})).unwrap()).send().await.unwrap()).await;
        let key=login["key"].as_str().unwrap().to_owned();
        let baseline=decoded(request(&h.client,&h.base,"msync","uploadChanges",&key,&batch("baseline",1)).send().await.unwrap()).await;
        assert_eq!(baseline["data"],json!([1,1]));
        let database=h.database();let directory=h.path().join("state/accounts").join(id).join("media");
        let before=metadata(&database,id);
        let temp=h.stop().await;
        let signal=temp.path().join("rename-phase");let backup_gate=temp.path().join("backup-gate");
        let mut child=Child(Command::new(binary())
            .args(["serve",temp.path().join("owner").to_str().unwrap(),ORIGIN,"127.0.0.1:0"])
            .env(if kill {"MEGURI_TEST_KILL_PHASE"} else {"MEGURI_TEST_FAIL_PHASE"},"owned_after_publish_rename")
            .env("MEGURI_TEST_SIGNAL_FILE",&signal).env("MEGURI_TEST_BACKUP_START_SIGNAL",&backup_gate)
            .stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap());
        let stdout=child.0.stdout.take().unwrap();
        let line=tokio::task::spawn_blocking(move || {
            let mut line=String::new();std::io::BufReader::new(stdout).read_line(&mut line).unwrap();line
        }).await.unwrap();
        let base=format!("http://{}",line.trim().strip_prefix("listening ").unwrap());
        wait_file(&backup_gate,&mut child).await;
        let client=reqwest::Client::builder().no_proxy().build().unwrap();
        let upload=request(&client,&base,"msync","uploadChanges",&key,&batch("new",25));
        let mut upload=Some(tokio::spawn(async move {upload.send().await}));
        if kill {
            wait_file(&signal,&mut child).await;
            assert_eq!(std::fs::read(&signal).unwrap(),b"owned_after_publish_rename");
        } else {
            assert_eq!(upload.take().unwrap().await.unwrap().unwrap().status(),503);
        }
        assert_eq!(metadata(&database,id),before);
        assert_eq!(blobs(&directory),2,"one unindexed renamed blob plus the baseline");
        // The first rename has happened; the other 24 cannot be referenced.
        child.0.kill().unwrap();child.0.wait().unwrap();drop(child);
        if let Some(upload)=upload {assert!(upload.await.unwrap().is_err());}
        let h=Harness::reopen(temp).await;
        assert_eq!(metadata(&database,id),before);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(),1);
        assert_eq!(std::fs::read(std::fs::read_dir(&directory).unwrap().next().unwrap().unwrap().path()).unwrap(),b"baseline bytes 0");
        let retry=decoded(request(&h.client,&h.base,"msync","uploadChanges",&key,&batch("new",25)).send().await.unwrap()).await;
        assert_eq!(retry["data"],json!([25,26]));
        assert_eq!(metadata(&database,id),(26,26,26));
        assert_eq!(h.service.temp.used(),0);let _=h.stop().await;
    }
}
