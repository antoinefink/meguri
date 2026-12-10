// SPDX-License-Identifier: MIT
#![cfg(feature="test-hooks")]
mod support;
use support::*;
use axum::{body::{Body, to_bytes}, http::{Request, StatusCode}, response::Response, Router};
use serde_json::{Value,json};
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap,sync::{Arc,Mutex,atomic::{AtomicBool,AtomicUsize,Ordering}}};

// Independently implemented signature verifier for the loopback protocol oracle.
// This fixture has no SDK, provider contact or credentials outside synthetic data.
fn mac(key: &[u8],data: &[u8]) -> Vec<u8> {
    let mut pad=vec![0;64];
    if key.len()>64 {pad[..32].copy_from_slice(&Sha256::digest(key));} else {pad[..key.len()].copy_from_slice(key);}
    let mut a:Vec<u8>=pad.iter().map(|b|b^54).collect();a.extend_from_slice(data);
    let mut b:Vec<u8>=pad.iter().map(|b|b^92).collect();b.extend_from_slice(&Sha256::digest(a));Sha256::digest(b).to_vec()
}
fn hex(bytes: &[u8]) -> String {bytes.iter().map(|b|format!("{b:02x}")).collect()}
#[derive(Default)]
struct Objects {
    bytes: Mutex<BTreeMap<String,Vec<u8>>>, calls: AtomicUsize, deletes: AtomicUsize,
    fail_put: AtomicBool, corrupt_get: AtomicBool, redirect: AtomicBool, extra_get: AtomicBool, fail_delete: AtomicBool,
}
struct Fixture {endpoint:String,state:Arc<Objects>,task:tokio::task::JoinHandle<()>}
impl Drop for Fixture {fn drop(&mut self){self.task.abort();}}
impl Fixture {
    async fn new() -> Self {
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint=format!("http://{}/safe-prefix",listener.local_addr().unwrap());
        let state=Arc::new(Objects::default());let fixture=state.clone();
        let app=Router::new().fallback(move |request|serve(fixture.clone(),request));
        let task=tokio::spawn(async move {axum::serve(listener,app).await.unwrap();});
        Self {endpoint,state,task}
    }
    fn settings(&self)->Value {json!({"endpoint":self.endpoint,"bucket":"synthetic-bucket","region":"auto","access_key_id":"fixture-key","secret_access_key":"fixture-value"})}
}
async fn serve(state:Arc<Objects>,request:Request<Body>)->Response {
    state.calls.fetch_add(1,Ordering::SeqCst);
    let (parts,body)=request.into_parts();let bytes=to_bytes(body,4*1024*1024).await.unwrap().to_vec();
    let path=parts.uri.path().to_owned();assert!(path.starts_with("/safe-prefix/synthetic-bucket/"));
    assert!(parts.uri.query().is_none());
    let h=|name:&str|parts.headers.get(name).unwrap().to_str().unwrap();
    let payload=hex(&Sha256::digest(&bytes));assert_eq!(h("x-amz-content-sha256"),payload);
    let stamp=h("x-amz-date");let date=&stamp[..8];let scope=format!("{date}/auto/s3/aws4_request");
    let canonical=[parts.method.as_str(),&path,"",&format!("host:{}\nx-amz-content-sha256:{payload}\nx-amz-date:{stamp}\n",h("host")),"host;x-amz-content-sha256;x-amz-date",&payload].join("\n");
    let string=format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",hex(&Sha256::digest(canonical.as_bytes())));
    let mut key=b"AWS4fixture-value".to_vec();for part in [date,"auto","s3","aws4_request"] {key=mac(&key,part.as_bytes());}
    assert_eq!(h("authorization"),format!("AWS4-HMAC-SHA256 Credential=fixture-key/{scope}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={}",hex(&mac(&key,string.as_bytes()))));
    if state.redirect.load(Ordering::SeqCst) {return Response::builder().status(307).header("location","http://127.0.0.1:1/forbidden").body(Body::empty()).unwrap();}
    let mut objects=state.bytes.lock().unwrap();
    let (code,body)=match parts.method.as_str() {
        "PUT" if state.fail_put.load(Ordering::SeqCst)=>(StatusCode::SERVICE_UNAVAILABLE,Vec::new()),
        "PUT"=>{objects.insert(path,bytes);(StatusCode::OK,Vec::new())},
        "GET"=>match objects.get(&path) {
            Some(v)=>{let mut b=v.clone();
                if state.corrupt_get.load(Ordering::SeqCst) {b[0]^=1;}
                if state.extra_get.load(Ordering::SeqCst) {b.push(0);}
                (StatusCode::OK,b)},
            None=>(StatusCode::NOT_FOUND,Vec::new()),
        },
        "DELETE" if state.fail_delete.load(Ordering::SeqCst)=>(StatusCode::SERVICE_UNAVAILABLE,Vec::new()),
        "DELETE"=>{state.deletes.fetch_add(1,Ordering::SeqCst);objects.remove(&path);(StatusCode::NO_CONTENT,Vec::new())},
        _=>panic!("unexpected method"),
    };
    Response::builder().status(code).body(Body::from(body)).unwrap()
}
async fn data(h:&Harness,cookie:&str)->Value {
    let response=h.get("/api/admin/backup-storage",Some(cookie)).await;assert_eq!(response.status(),200);
    let text=response.text().await.unwrap();assert!(!text.contains("fixture-key"));assert!(!text.contains("fixture-value"));
    serde_json::from_str::<Value>(&text).unwrap()["data"].clone()
}
fn scalar(h:&Harness,sql:&str)->i64 {rusqlite::Connection::open(h.database()).unwrap().query_row(sql,[],|r|r.get(0)).unwrap()}
#[tokio::test]
async fn admin_probe_failure_origin_gate_and_permanent_restart() {
    let fixture=Fixture::new().await;let h=Harness::new().await;h.setup().await;
    let admin=h.login("root.admin",PASSWORD).await;
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),None).await.status(),401);
    assert_eq!(h.get("/api/admin/backup-storage",None).await.status(),401);
    let invite=h.invite(&admin).await;
    let response=h.post("/api/invitations/claim",json!({"token":invite,"username":"storage.member","password":PASSWORD}),None).await;assert_eq!(response.status(),201);
    let member=h.login("storage.member",PASSWORD).await;
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&member)).await.status(),403);
    assert_eq!(h.get("/api/admin/backup-storage",Some(&member)).await.status(),403);
    assert_eq!(h.client.post(format!("{}/api/admin/backup-storage",h.base)).header("cookie",&admin).header("origin","https://elsewhere.test").json(&fixture.settings()).send().await.unwrap().status(),403);
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),0);
    for corrupt in [false,true] {
        fixture.state.fail_put.store(!corrupt,Ordering::SeqCst);fixture.state.corrupt_get.store(corrupt,Ordering::SeqCst);
        assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),503);
        assert_eq!(data(&h,&admin).await["current_storage"],"disk");
        assert!(fixture.state.bytes.lock().unwrap().is_empty());
    }
    assert_eq!(fixture.state.deletes.load(Ordering::SeqCst),2);
    fixture.state.fail_put.store(false,Ordering::SeqCst);fixture.state.corrupt_get.store(false,Ordering::SeqCst);
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),200);
    assert_eq!(data(&h,&admin).await["current_storage"],"s3");
    let calls=fixture.state.calls.load(Ordering::SeqCst);
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),409);
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),calls);
    let temp=h.stop().await;fixture.state.fail_put.store(true,Ordering::SeqCst);
    let h=Harness::reopen(temp).await;assert_eq!(data(&h,&admin).await["current_storage"],"s3");
    let _=h.stop().await;
}
#[tokio::test]
async fn concurrent_save_and_revoked_original_session_never_commit() {
    let fixture=Fixture::new().await;let h=Harness::new().await;h.setup().await;let admin=h.login("root.admin",PASSWORD).await;
    let invitation=h.invite(&admin).await;
    assert_eq!(h.post("/api/invitations/claim",json!({"token":invitation,"username":"save.member","password":PASSWORD}),None).await.status(),201);
    let member=h.login("save.member",PASSWORD).await;
    let pause=h.service.hooks.arm("backup_storage_before_commit");
    let client=h.client.clone();let url=format!("{}/api/admin/backup-storage",h.base);let cookie=admin.clone();let settings=fixture.settings();
    let pending=tokio::spawn(async move {client.post(url).header("origin",ORIGIN).header("cookie",cookie).json(&settings).send().await.unwrap()});
    pause.arrived().await;
    let calls=fixture.state.calls.load(Ordering::SeqCst);
    let actor=h.service.browser_authority(secret(&member)).await.unwrap();
    let settings=serde_json::from_value(fixture.settings()).unwrap();
    assert_eq!(h.service.save_backup_storage(actor,settings).await.err().unwrap().code,"permission_denied");
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),409);
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),calls);
    assert_eq!(h.post("/api/logout",json!({}),Some(&admin)).await.status(),200);
    pause.resume();assert_eq!(pending.await.unwrap().status(),409);
    let admin=h.login("root.admin",PASSWORD).await;assert_eq!(data(&h,&admin).await["current_storage"],"disk");
    let _=h.stop().await;
}
#[tokio::test]
async fn failed_migration_preserves_disk_then_remote_collection_and_media_restore_after_restart() {
    use super::backup_round_trip::{collection,decoded,media,media_batch,native,study_rows};
    let fixture=Fixture::new().await;let h=Harness::new().await;let account=h.setup().await;
    let id=account["id"].as_str().unwrap().to_owned();let admin=h.login("root.admin",PASSWORD).await;
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let original_media=vec![0x5a;4*1024*1024+17];
    let seed=h.temp.path().join("original.anki2");let before=collection(&seed,false);let expected=study_rows(&seed);
    assert_eq!(decoded(native(&h.client,&h.base,"sync","upload",&key,&before).await).await,b"OK");
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",Some(original_media.as_slice()))])).await;
    let at=time::OffsetDateTime::now_utc().unix_timestamp().div_euclid(86400)*86400;
    h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
    let history=h.get("/api/me/backups",Some(&admin)).await.json::<Value>().await.unwrap();
    let point=history["data"]["backups"][0]["id"].as_str().unwrap().to_owned();
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let payload:String=c.query_row("SELECT payload FROM backup_points WHERE id=?1",[&point],|r|r.get(0)).unwrap();
    let blob:String=c.query_row("SELECT blob FROM media_names WHERE account_id=?1 AND name='historical.bin'",[&id],|r|r.get(0)).unwrap();drop(c);
    let payload_path=h.path().join("state/accounts").join(&id).join("backups").join(&payload);
    let media_path=h.path().join("state/accounts").join(&id).join("media").join(&blob);
    assert!(payload_path.exists());
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),200);
    fixture.state.fail_put.store(true,Ordering::SeqCst);
    h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_points"),0);
    assert!(payload_path.exists());assert!(media_path.exists());
    assert_eq!(h.get("/api/me/backups",Some(&admin)).await.json::<Value>().await.unwrap(),history);
    fixture.state.fail_put.store(false,Ordering::SeqCst);
    h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_points"),1);
    assert!(!payload_path.exists());assert!(media_path.exists(),"live native media stays pinned");
    // Unchanged media is deduplicated when a new collection point is published.
    let after=collection(&h.temp.path().join("changed.anki2"),true);
    assert_eq!(decoded(native(&h.client,&h.base,"sync","upload",&key,&after).await).await,b"OK");
    h.service.capture_account_backup_at(id.clone(),at+86400).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_objects WHERE kind='media' AND state=1"),1);
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",None),("later.bin",Some(b"later media"))])).await;
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let active_blob:String=c.query_row("SELECT blob FROM media_names WHERE account_id=?1 AND name='later.bin'",[&id],|r|r.get(0)).unwrap();drop(c);
    let active_path=media_path.parent().unwrap().join(active_blob);
    assert!(media_path.exists());
    let calls=fixture.state.calls.load(Ordering::SeqCst);
    h.service.maintain_media_at(at+86400).await.unwrap();
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),calls,"online media cleanup performs no network I/O");
    assert!(!media_path.exists(),"committed remote-only history is reclaimed online");
    assert_eq!(std::fs::read(&active_path).unwrap(),b"later media","active media stays local");
    assert_eq!(scalar(&h,"SELECT count(*) FROM media_blobs"),2,"remote references retain their native manifest");
    let temp=h.stop().await;
    // Service::open itself must perform no remote I/O and must accept the
    // durably offloaded historical file before its byte-exact remote restore.
    let calls=fixture.state.calls.load(Ordering::SeqCst);
    let root=meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"),false).unwrap();
    let service=meguri_sync_server::Service::open(root,meguri_sync_server::Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),calls);
    assert!(!media_path.exists());
    let c=rusqlite::Connection::open(temp.path().join("owner/state/accounts.sqlite")).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM remote_media_offloads WHERE account_id=?1 AND blob=?2",rusqlite::params![id,blob],|r|r.get::<_,i64>(0)).unwrap(),1);drop(c);
    drop(service);
    let h=Harness::reopen(temp).await;
    // A corrupt read cannot publish an intent or bypass the safety copy.
    fixture.state.corrupt_get.store(true,Ordering::SeqCst);
    assert_eq!(h.post(&format!("/api/me/backups/{point}/restore"),json!({}),Some(&admin)).await.status(),503);
    assert_eq!(scalar(&h,"SELECT count(*) FROM backup_restores"),0);
    fixture.state.corrupt_get.store(false,Ordering::SeqCst);
    // A failed remote safety upload must also leave live state untouched.
    fixture.state.fail_put.store(true,Ordering::SeqCst);
    for _ in 0..3 {
        assert_eq!(h.post(&format!("/api/me/backups/{point}/restore"),json!({}),Some(&admin)).await.status(),503);
        assert_eq!(scalar(&h,"SELECT count(*) FROM backup_restores"),0);
        assert!(!media_path.exists(),"unsuccessful preparation keeps historical media in scoped scratch");
        assert_eq!(h.service.temp.used(),0,"all materialization holds settle after cleanup");
        assert!(!std::fs::read_dir(media_path.parent().unwrap()).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with("stage-")));
    }
    fixture.state.fail_put.store(false,Ordering::SeqCst);
    let pause=h.service.hooks.arm("backup_restore_before_commit");
    let service=h.service.clone();let actor=service.browser_authority(secret(&admin)).await.unwrap();let selected=point.clone();
    let pending=tokio::spawn(async move {service.restore_backup(actor,selected).await});
    pause.arrived().await;
    assert!(!media_path.exists(),"downloaded media stays staged until intent publication");
    assert!(h.service.temp.used()>=original_media.len() as u64,"new media bytes remain reserved through safety preparation");
    assert!(h.service.temp.used()<8*1024*1024,"transfer buffers are released before intent publication");
    pause.resume();pending.await.unwrap().unwrap();
    assert_eq!(h.service.temp.used(),0);
    assert!(media_path.exists());
    let restored=decoded(native(&h.client,&h.base,"sync","download",&key,b"{}").await).await;
    let path=h.temp.path().join("restored.anki2");std::fs::write(&path,restored).unwrap();assert_eq!(study_rows(&path),expected);
    let request=serde_json::to_vec(&json!({"files":["historical.bin"]})).unwrap();
    let bytes=decoded(native(&h.client,&h.base,"msync","downloadFiles",&key,&request).await).await;
    let mut zip=zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();let mut bytes=Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name("0").unwrap(),&mut bytes).unwrap();assert_eq!(bytes,original_media);drop(zip);
    assert_eq!(scalar(&h,"SELECT count(*) FROM backup_restores"),0);
    let temp=h.stop().await;let h=Harness::reopen(temp).await;
    assert_eq!(data(&h,&admin).await["current_storage"],"s3");let _=h.stop().await;
}
#[tokio::test]
async fn protocol_rejects_redirect_overread_and_delete_failure_and_invalid_settings_make_no_request() {
    let fixture=Fixture::new().await;let h=Harness::new().await;h.setup().await;let admin=h.login("root.admin",PASSWORD).await;
    for (field,value) in [("endpoint","https://objects.example.test/a/../b"),("endpoint","https://objects.example.test/%252f"),("endpoint","http://example.test"),("bucket","../other"),("region","auto/other"),("access_key_id","key\nheader")] {
        let mut settings=fixture.settings();settings[field]=json!(value);
        assert_eq!(h.post("/api/admin/backup-storage",settings,Some(&admin)).await.status(),400);
    }
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),0);
    fixture.state.redirect.store(true,Ordering::SeqCst);
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),503);
    assert_eq!(fixture.state.calls.load(Ordering::SeqCst),2,"PUT plus cleanup DELETE, no redirects");
    fixture.state.redirect.store(false,Ordering::SeqCst);fixture.state.extra_get.store(true,Ordering::SeqCst);
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),503);
    assert!(fixture.state.bytes.lock().unwrap().is_empty());
    fixture.state.extra_get.store(false,Ordering::SeqCst);fixture.state.fail_delete.store(true,Ordering::SeqCst);
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),503);
    assert_eq!(data(&h,&admin).await["current_storage"],"disk");let _=h.stop().await;
}

#[tokio::test]
async fn activation_between_capture_and_publication_refuses_daily_and_safety_points() {
    for safety in [false,true] {
        let fixture=Fixture::new().await;let h=Harness::new().await;let account=h.setup().await;
        let id=account["id"].as_str().unwrap().to_owned();let admin=h.login("root.admin",PASSWORD).await;
        let at=time::OffsetDateTime::now_utc().unix_timestamp();
        h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
        let c=rusqlite::Connection::open(h.database()).unwrap();
        let point:String=c.query_row("SELECT id FROM backup_points WHERE account_id=?1",[&id],|r|r.get(0)).unwrap();drop(c);
        let pointer=h.path().join("state/accounts").join(&id).join("current-collection");
        let before=std::fs::read(&pointer).unwrap();
        let pause=h.service.hooks.arm(if safety {"backup_restore_before_commit"} else {"backup_before_publication"});
        let service=h.service.clone();let actor=h.service.browser_authority(secret(&admin)).await.unwrap();
        let a=id.clone();let p=point.clone();
        let pending=tokio::spawn(async move {
            if safety {service.restore_backup(actor,p).await}
            else {service.capture_account_backup_at(a,at+86400).await}
        });
        pause.arrived().await;
        assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),200);
        pause.resume();assert_eq!(pending.await.unwrap().unwrap_err().code,"busy");
        assert_eq!(scalar(&h,"SELECT count(*) FROM backup_points"),1);
        assert_eq!(scalar(&h,"SELECT count(*) FROM backup_restores"),0);
        assert_eq!(std::fs::read(&pointer).unwrap(),before);
        if safety {
            assert_eq!(h.post(&format!("/api/me/backups/{point}/restore"),json!({}),Some(&admin)).await.status(),200);
        } else {h.service.capture_account_backup_at(id,at+86400).await.unwrap();}
        assert_eq!(scalar(&h,"SELECT count(*) FROM backup_points"),2);
        assert_eq!(scalar(&h,"SELECT count(*) FROM remote_points"),if safety {1} else {2});
        let _=h.stop().await;
    }
}

#[tokio::test]
async fn two_corrupt_old_points_cannot_starve_a_newer_migration() {
    use super::backup_round_trip::{collection,decoded,native};
    let fixture=Fixture::new().await;let h=Harness::new().await;let account=h.setup().await;
    let id=account["id"].as_str().unwrap().to_owned();let admin=h.login("root.admin",PASSWORD).await;
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let seed=h.temp.path().join("migration.anki2");collection(&seed,false);
    let at=time::OffsetDateTime::now_utc().unix_timestamp();
    for day in 0..3 {
        let c=meguri_sync_server::collection::schema::open(&seed,true).unwrap();
        c.execute("UPDATE col SET mod=?1",[1000+day]).unwrap();
        meguri_sync_server::collection::schema::checkpoint(&c).unwrap();drop(c);
        assert_eq!(decoded(native(&h.client,&h.base,"sync","upload",&key,&std::fs::read(&seed).unwrap()).await).await,b"OK");
        h.service.capture_account_backup_at(id.clone(),at+day*86400).await.unwrap();
    }
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let points=c.prepare("SELECT id,payload FROM backup_points ORDER BY created_at,id").unwrap()
        .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();drop(c);
    assert_eq!(points.len(),3);
    for (_,payload) in &points[..2] {
        let path=h.path().join("state/accounts").join(&id).join("backups").join(payload);
        let mut bytes=std::fs::read(&path).unwrap();bytes[0]^=1;std::fs::write(path,bytes).unwrap();
    }
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),200);
    let deletes=fixture.state.deletes.load(Ordering::SeqCst);
    h.service.capture_account_backup_at(id.clone(),at+2*86400).await.unwrap();
    assert_eq!(scalar(&h,"SELECT coalesce(sum(attempted_chunks),0) FROM remote_objects"),0,"corrupt local bytes never reach PUT admission");
    assert_eq!(scalar(&h,"SELECT sum(attempts) FROM remote_migration_attempts"),2);
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_points"),0);
    h.service.capture_account_backup_at(id.clone(),at+2*86400).await.unwrap();
    assert_eq!(scalar(&h,"SELECT sum(attempts) FROM remote_migration_attempts"),4);
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let published:String=c.query_row("SELECT backup_id FROM remote_points",[],|r|r.get(0)).unwrap();drop(c);
    assert_eq!(published,points[2].0);
    h.service.capture_backups_at(at+2*86400).await.unwrap();
    assert_eq!(fixture.state.deletes.load(Ordering::SeqCst),deletes,"zero-attempt generations require no provider DELETEs");
    assert_eq!(scalar(&h,"SELECT coalesce(sum(deleted_chunks),0) FROM remote_objects"),0);
    assert_eq!(h.post(&format!("/api/admin/accounts/{id}/reset-data"),json!({}),Some(&admin)).await.status(),200);
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_migration_attempts"),0);
    let _=h.stop().await;
}

#[tokio::test]
async fn missing_native_history_requires_an_offload_marker_even_after_remote_gc() {
    use super::backup_round_trip::{media,media_batch};
    let fixture=Fixture::new().await;let h=Harness::new().await;let account=h.setup().await;
    let id=account["id"].as_str().unwrap().to_owned();let admin=h.login("root.admin",PASSWORD).await;
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",Some(b"historical bytes"))])).await;
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let blob:String=c.query_row("SELECT blob FROM media_names WHERE account_id=?1",[&id],|r|r.get(0)).unwrap();drop(c);
    let path=h.path().join("state/accounts").join(&id).join("media").join(&blob);
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",None)])).await;
    // Native defaults fail closed even when a historical blob has no live name
    // or backup reference, both before and after S3 activation.
    let temp=h.stop().await;
    let bytes=std::fs::read(&path).unwrap();std::fs::remove_file(&path).unwrap();
    let root=meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"),false).unwrap();
    assert!(root.check_initialized().is_err());
    use std::{io::Write,os::unix::fs::OpenOptionsExt};
    let mut file=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap();
    file.write_all(&bytes).unwrap();file.sync_all().unwrap();drop(file);drop(root);
    let h=Harness::reopen(temp).await;
    // Reintroduce the native name so a real capture includes this blob.
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",Some(b"historical bytes"))])).await;
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let blob:String=c.query_row("SELECT blob FROM media_names WHERE account_id=?1",[&id],|r|r.get(0)).unwrap();drop(c);
    let path=h.path().join("state/accounts").join(&id).join("media").join(&blob);
    let at=time::OffsetDateTime::now_utc().unix_timestamp()+86400;
    h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
    assert_eq!(h.post("/api/admin/backup-storage",fixture.settings(),Some(&admin)).await.status(),200);
    h.service.capture_account_backup_at(id.clone(),at).await.unwrap();
    media(&h.client,&h.base,&key,"uploadChanges",&media_batch(&[("historical.bin",None)])).await;
    let temp=h.stop().await;let h=Harness::reopen(temp).await;
    assert!(!path.exists());
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),1);
    h.service.maintain_media_at(at+60*86400).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),1,"retained backup references preserve the marker at any age");
    assert_eq!(scalar(&h,"SELECT count(*) FROM media_blobs m JOIN remote_media_offloads o USING(account_id,blob) WHERE m.retired_at IS NOT NULL"),0);
    // Expire the stopped synthetic fixture's points, then use real orphan GC.
    let temp=h.stop().await;
    let c=rusqlite::Connection::open(temp.path().join("owner/state/accounts.sqlite")).unwrap();
    c.execute_batch("PRAGMA foreign_keys=ON; DELETE FROM backup_points;").unwrap();drop(c);
    let h=Harness::reopen(temp).await;h.service.capture_backups_at(at).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_objects WHERE kind='media'"),0);
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),1);
    let temp=h.stop().await;
    let root=meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"),false).unwrap();
    root.check_initialized().unwrap();
    // The marker is never permission to lose a blob required by a live name.
    let c=rusqlite::Connection::open(root.database()).unwrap();
    c.execute("UPDATE media_names SET blob=?1 WHERE account_id=?2 AND name='historical.bin'",rusqlite::params![blob,id]).unwrap();drop(c);
    assert!(root.check_initialized().is_err());
    let c=rusqlite::Connection::open(root.database()).unwrap();
    c.execute("UPDATE media_names SET blob=NULL WHERE account_id=?1 AND name='historical.bin'",[&id]).unwrap();drop(c);
    root.check_initialized().unwrap();drop(root);
    // Account startup tolerates missing history with the marker and its first
    // real cleanup sweep starts the retirement window against wall time.
    let h=Harness::reopen(temp).await;
    h.service.maintain_media_at(at).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),1);
    let c=rusqlite::Connection::open(h.database()).unwrap();
    let retired_at=c.query_row("SELECT retired_at FROM media_blobs JOIN remote_media_offloads USING(account_id,blob)",[],|r|r.get::<_,Option<i64>>(0)).unwrap().expect("startup cleanup persisted a retirement timestamp");
    drop(c);
    assert!(retired_at<=at,"retirement starts no later than the fixture's future time");
    h.service.maintain_media_at(retired_at+30*86400-1).await.unwrap();
    // The account cursor wraps on an idle tick.
    h.service.maintain_media_at(retired_at+30*86400-1).await.unwrap();
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),1,"under-age markers survive");
    h.service.maintain_media_at(retired_at+30*86400).await.unwrap();
    h.service.maintain_media_at(retired_at+30*86400).await.unwrap();
    let c=rusqlite::Connection::open(h.database()).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM media_blobs WHERE account_id=?1 AND blob=?2",rusqlite::params![id,blob],|r|r.get::<_,i64>(0)).unwrap(),0,"expired unreferenced native metadata is reclaimed");
    drop(c);
    assert_eq!(scalar(&h,"SELECT count(*) FROM remote_media_offloads"),0,"offload marker cascades with its manifest");
    let temp=h.stop().await;
    let root=meguri_sync_server::DataRoot::acquire(&temp.path().join("owner"),false).unwrap();
    root.check_initialized().unwrap();
}
