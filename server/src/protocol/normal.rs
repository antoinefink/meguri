// SPDX-License-Identifier: MIT
use crate::{Error, Result, Service, NativeAuthority, collection::{schema,session::{self,Round,Phase},graves,changes,chunks,sanity}};
use axum::{body::Body,response::Response};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{sync::Arc,time::Instant};

#[derive(Deserialize)]
struct Start { #[serde(rename="minUsn")] min:i32, lnewer:bool, graves:Box<RawValue> }
#[derive(Deserialize)] struct Graves {chunk:graves::Graves}
#[derive(Deserialize)] struct Changes {changes:changes::Changes}
#[derive(Deserialize)] struct Chunk {chunk:chunks::Chunk}
#[derive(Deserialize)] struct Sanity {client:sanity::Counts}
#[derive(Deserialize)] struct Empty {}
fn encode(value:&impl serde::Serialize)->Result<Vec<u8>> {serde_json::to_vec(value).map_err(|_|Error::new("internal_error"))}

pub(super) async fn handle(service:Arc<Service>,authority:NativeAuthority,key:String,method:String,body:&mut Body,log:&mut Option<super::NativeLog>)->Result<Response> {
    if key.is_empty() {return Err(Error::new("invalid_request"));}
    // Decompress before acquiring the account barrier. Decode/merge errors are
    // then retired only if the request owns the currently live round.
    let bytes=if matches!(method.as_str(),"start"|"chunk"|"sanityCheck2"|"finish"|"abort") {
        super::framing::receive_small(service.clone(),body).await
    } else {
        super::framing::receive(service.clone(),body,move |reader,limit| {
            let mut bytes=Vec::new();super::framing::decode(reader,&mut bytes,limit)?;Ok(bytes)
        }).await
    };
    let gate=service.publication_barrier(&authority).await?;
    let slot=service.normal_sessions.slot(authority.account_id(),gate.clone())?;
    let study_sessions=service.study_sessions.clone();
    let owner=service.metadata.owner();
    let capacity=service.collections.clone();let budget=service.temp.clone();
    let identity=authority.clone();
    let finish=method=="finish";
    let (output,sanity_result)=service.collection_operation(authority,false,move |root| {
        let mut sanity_result=None;
        let mut state=slot.0.lock().map_err(|_|Error::new("storage_unavailable"))?;
        if state.as_ref().is_some_and(|r|r.completed.elapsed()>=session::IDLE) {state.take();gate.set_round(None)?;}
        let owns=state.as_ref().is_some_and(|r|r.key==key && r.credential_generation==identity.credential_generation());
        if method!="start" && !owns {return Err(session::conflict());}
        let result=(|| {
            let bytes=bytes?;
            if method=="start" {
                let start:Start=super::framing::json(&bytes)?;
                if start.graves.get()!="null" {return Err(Error::new("invalid_request"));}
                if root.collection_schema_floor(identity.account_id())?.is_some_and(|floor|start.min<floor) {
                    return Err(session::conflict());
                }
                // A valid admitted start replaces any unfinished owner, even
                // when it reuses the same session key.
                state.take();gate.set_round(None)?;
                let permit=capacity.acquire()?;
                let path=root.collection_path(identity.account_id())?;
                crate::storage::private_collection_file(&path)?;
                let mut base=std::fs::metadata(&path)?.len();
                let mut wal=path.as_os_str().to_os_string();wal.push("-wal");
                match std::fs::metadata(&wal) {
                    Ok(metadata)=>base=base.checked_add(metadata.len()).ok_or(Error::new("storage_unavailable"))?,
                    Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
                    Err(e)=>return Err(e.into()),
                }
                // Limit per-round growth, reserve database/WAL/snapshot space
                // first, and prohibit repeated dirty-page spills to the WAL.
                let maximum=base.checked_add(16*1024*1024).ok_or(Error::new("storage_unavailable"))?;
                let reservation=budget.reserve(maximum.checked_mul(4).ok_or(Error::new("storage_unavailable"))?)?;
                let db=schema::open(&path,true)?;
                let page_size:i64=db.pragma_query_value(None,"page_size",|r|r.get(0))?;
                let page_size=u64::try_from(page_size).map_err(|_|Error::new("storage_unavailable"))?;
                let max_pages=i64::try_from(maximum/page_size).map_err(|_|Error::new("storage_unavailable"))?;
                db.pragma_update(None,"max_page_count",max_pages)?;
                db.pragma_update(None,"temp_store",2)?;
                db.pragma_update(None,"cache_spill",false)?;
                db.execute_batch("BEGIN IMMEDIATE")?;
                let usn:i32=db.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get(0))?;
                usn.checked_add(1).ok_or(Error::new("storage_unavailable"))?;
                let round=Round {db,path,key:key.clone(),credential_generation:identity.credential_generation(),usn,min_usn:start.min,newer:start.lnewer,phase:Phase::Graves,completed:Instant::now(),cursor:[None;3],exhausted:[false;3],turn:0,_capacity:permit,_reservation:reservation,_root:owner};
                let response=encode(&graves::outgoing(&round.db,round.min_usn)?)?;
                let mut round=round;round.completed=Instant::now();
                *state=Some(round);gate.set_round(Some(slot.clone()))?;
                return Ok(response);
            }
            let r=state.as_mut().ok_or(session::conflict())?;
            if r.path!=root.collection_path(identity.account_id())? {return Err(session::conflict());}
            let output=match method.as_str() {
                "abort"=> {let _:Empty=super::framing::json(&bytes)?;encode(&())?},
                "applyGraves"=> {
                    r.require(Phase::Graves)?;
                    let g:Graves=super::framing::json(&bytes)?;graves::apply(&r.db,g.chunk,r.usn)?;encode(&())?
                },
                "applyChanges"=> {
                    r.require(Phase::Graves)?;
                    let incoming:Changes=super::framing::json(&bytes)?;
                    r.snapshot_rows()?;
                    let output=encode(&changes::outgoing(&r.db,r.min_usn,r.newer)?)?;
                    changes::apply(r,incoming.changes)?;
                    r.phase=Phase::Sending;output
                },
                "chunk"=> {
                    r.require(Phase::Sending)?;
                    let _:Empty=super::framing::json(&bytes)?;
                    let chunk=chunks::outgoing(r)?;
                    let delivered=chunk["revlog"].as_array().into_iter().flatten().filter_map(|row|row[0].as_i64()).collect();
                    study_sessions.delivered(identity.account_id(),Some(&delivered))?;
                    if chunk["done"]==true {r.phase=Phase::Receiving;}
                    encode(&chunk)?
                },
                "applyChunk"=> {
                    r.require(Phase::Receiving)?;
                    let request:Chunk=super::framing::json(&bytes)?;
                    let done=request.chunk.done;
                    chunks::apply(r,request.chunk)?;
                    if done {r.phase=Phase::Sanity;}
                    encode(&())?
                },
                "sanityCheck2"=> {
                    r.require(Phase::Sanity)?;
                    let request:Sanity=super::framing::json(&bytes)?;
                    let client=request.client.compared();let server=sanity::counts(&r.db)?;
                    let ok=client==server;
                    let response=encode(&serde_json::json!({"status":if ok {"ok"} else {"bad"},"c":client,"s":server}))?;
                    if ok {r.phase=Phase::Finish;r.completed=Instant::now();} else {state.take();gate.set_round(None)?;}
                    sanity_result=Some(ok);
                    return Ok(response);
                },
                "finish"=> {
                    r.require(Phase::Finish)?;
                    let _:Empty=super::framing::json(&bytes)?;
                    let next=r.usn.checked_add(1).ok_or(Error::new("storage_unavailable"))?;
                    let stamp=(time::OffsetDateTime::now_utc().unix_timestamp_nanos()/1_000_000) as i64;
                    let stamp=crate::collection::schema::sync_stamp(&r.db,stamp)?;
                    let response=encode(&stamp)?;
                    r.db.execute("UPDATE col SET mod=?1,ls=?1,usn=?2 WHERE id=1",rusqlite::params![stamp,next])?;
                    crate::accounts::phase("normal_before_commit")?;
                    r.db.execute_batch("COMMIT")?;
                    // The round is retired before any acknowledgement work.
                    state.take();gate.set_round(None)?;
                    crate::accounts::phase("normal_after_commit")?;
                    return Ok(response);
                },
                _=>return Err(Error::new("route_not_found")),
            };
            if method=="abort" {state.take();gate.set_round(None)?;}
            else if let Some(r)=state.as_mut() {r.completed=Instant::now();}
            Ok(output)
        })();
        if result.is_err() && (owns || method=="start" && state.as_ref().is_some_and(|r|r.key==key)) {
            state.take();gate.set_round(None)?;
        }
        result.map(|output|(output,sanity_result))
    }).await?;
    if let Some(log)=log {
        log.sanity=sanity_result;
        if finish {log.milestone=Some("normal_committed");}
    }
    super::framing::response(&output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value,json};
    use std::os::unix::fs::PermissionsExt;

    async fn request(client:&reqwest::Client,address:std::net::SocketAddr,key:&str,method:&str,body:Value)->(reqwest::StatusCode,Vec<u8>) {
        let response=client.post(format!("http://{address}/sync/{method}"))
            .header("anki-sync",json!({"v":11,"k":key,"s":"schema-floor","c":"synthetic"}).to_string())
            .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap()).send().await.unwrap();
        (response.status(),response.bytes().await.unwrap().to_vec())
    }
    fn start(minimum:i32)->Value {json!({"minUsn":minimum,"lnewer":false,"graves":null})}

    #[tokio::test]
    async fn metadata_before_schema_publication_cannot_admit_an_old_normal_start() {
        let temp=tempfile::tempdir().unwrap();
        let mut root=crate::DataRoot::acquire(&temp.path().join("owner"),true).unwrap();root.init().unwrap();
        let setup=std::fs::read_to_string(root.setup_file()).unwrap();
        let service=Service::open(root,crate::Config::new("https://example.test","127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
        let ip="127.0.0.1".parse().unwrap();
        let id=service.claim(ip,"setup",setup.trim().into(),"synthetic","synthetic password".into()).await.unwrap().id;
        let (_,key)=service.native_login(ip,"synthetic","synthetic password".into()).await.unwrap();
        let authority=service.validate_hostkey(&key).await.unwrap();
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();
        let app=crate::httpapi::router(service.clone());
        let (stop,stopped)=tokio::sync::oneshot::channel();
        let server=tokio::spawn(async move {
            axum::serve(listener,app.into_make_service_with_connect_info::<std::net::SocketAddr>())
                .with_graceful_shutdown(async {let _=stopped.await;}).await.unwrap();
        });
        let client=reqwest::Client::builder().no_proxy().build().unwrap();
        // Historical generations have no floor and retain their admission rule.
        assert_eq!(request(&client,address,&key,"start",start(0)).await.0,200);
        assert_eq!(request(&client,address,&key,"abort",json!({})).await.0,200);
        let (status,bytes)=request(&client,address,&key,"meta",json!({"v":11,"cv":"synthetic"})).await;
        assert_eq!(status,200);
        let old:Value=serde_json::from_slice(&zstd::stream::decode_all(bytes.as_slice()).unwrap()).unwrap();
        let old_usn=i32::try_from(old["usn"].as_i64().unwrap()).unwrap();
        let floor=old_usn.checked_add(3).unwrap();
        let account=id.clone();
        service.collection_operation(authority.clone(),true,move |root| {
            // Synthetic server-side schema publication uses a new physical file
            // and the new post-append col.usn, as the MCP caller will do.
            let generation=root.stage_collection(&account)?;
            schema::create_blank(&generation.path,123,456)?;
            let db=schema::open(&generation.path,true)?;
            db.execute("UPDATE col SET scm=789,mod=789,usn=?1 WHERE id=1",[floor])?;drop(db);
            generation.set_schema_floor(floor)?;
            generation.activate()?;
            root.cleanup_collection_generations(&account)
        }).await.unwrap();
        for minimum in [old_usn,floor-1] {
            let (status,bytes)=request(&client,address,&key,"start",start(minimum)).await;
            assert_eq!(status,409);assert_eq!(bytes,b"invalid_session");
        }
        let gate=service.publication_barrier(&authority).await.unwrap();
        let slot=service.normal_sessions.slot(&id,gate).unwrap();
        assert!(slot.0.lock().unwrap().is_none());
        assert_eq!(request(&client,address,&key,"start",start(floor)).await.0,200);
        assert_eq!(request(&client,address,&key,"abort",json!({})).await.0,200);

        let (status,bytes)=request(&client,address,&key,"download",json!({})).await;
        assert_eq!(status,200);
        let downloaded=temp.path().join("downloaded.anki2");
        std::fs::write(&downloaded,zstd::stream::decode_all(bytes.as_slice()).unwrap()).unwrap();
        std::fs::set_permissions(&downloaded,std::fs::Permissions::from_mode(0o600)).unwrap();
        let db=schema::open(&downloaded,false).unwrap();
        let downloaded_usn:i32=db.query_row("SELECT usn FROM col WHERE id=1",[],|r|r.get(0)).unwrap();
        assert_eq!(downloaded_usn,floor+1);
        assert_eq!(request(&client,address,&key,"start",start(downloaded_usn)).await.0,200);
        assert_eq!(request(&client,address,&key,"abort",json!({})).await.0,200);
        // A download advances col.usn; it does not lower the generation floor.
        assert_eq!(request(&client,address,&key,"start",start(old_usn)).await.0,409);
        stop.send(()).unwrap();server.await.unwrap();
    }
}
