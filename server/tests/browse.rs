// SPDX-License-Identifier: MIT
//! W12 through real browser authentication, loopback HTTP and native sync.
#![cfg(feature="test-hooks")]
mod support;
use support::*;
use meguri_sync_server::collection::schema;
use meguri_model::proto::{ProtoBlob, deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,notetype::{FieldConfig,NotetypeConfig,TemplateConfig}};
use rusqlite::params;
use serde_json::{Value,json};
use std::path::PathBuf;
fn current(h:&Harness,id:&str)->PathBuf {
    let account=h.path().join("state/accounts").join(id);
    let pointer=std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|s|s.strip_prefix("generation=")).unwrap();
    account.join("generations").join(generation).join("collection.anki2")
}
fn seed(h:&Harness,id:&str) {
    let mut db=schema::open(&current(h,id),true).unwrap(); let tx=db.transaction().unwrap();
    let common=ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned();
    let mut normal=NormalDeck::default();normal.config_id=1;
    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    for (did,name) in [(1,"Spanish"),(2,"Other")] {tx.execute("INSERT INTO decks VALUES(?1,?2,0,0,?3,?4)",params![did,name,common,kind]).unwrap();}
    let mut config=DeckConfigMessage::default();config.new_card_insert_order=1;
    tx.execute("INSERT INTO deck_config VALUES(1,'Ordered',0,0,?1)",[ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
    for (mid,name,fields,count) in [(10,"Vocabulary",vec!["Spanish","English","Example"],1),(20,"Two directions",vec!["Spanish","English","Example"],2),(30,"Other type",vec!["Front"],1)] {
        tx.execute("INSERT INTO notetypes VALUES(?1,?2,0,0,?3)",params![mid,name,ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
        for (ord,name) in fields.iter().enumerate() {tx.execute("INSERT INTO fields VALUES(?1,?2,?3,?4)",params![mid,ord as i64,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();}
        for ord in 0..count {
            let mut config=TemplateConfig::default();config.q_format=format!("{{{{{}}}}}",fields[ord]);config.a_format="{{Spanish}} {{English}}".into();
            tx.execute("INSERT INTO templates VALUES(?1,?2,?3,0,0,?4)",params![mid,ord as i64,if ord==0 {"Forward"} else {"Reverse"},ProtoBlob::new(config).to_bytes().into_owned()]).unwrap();
        }
    }
    tx.execute("INSERT INTO config VALUES('nextPos',0,0,?1)",[b"1".as_slice()]).unwrap();tx.commit().unwrap();
}
async fn request(h:&Harness,cookie:&str,id:&str,action:&str,body:Value)->reqwest::Response {
    h.client.post(format!("{}/api/me/browse/{action}",h.base)).header("origin",ORIGIN).header("cookie",cookie)
        .header("X-Meguri-Expected-Account",id).json(&body).send().await.unwrap()
}
async fn data(h:&Harness,cookie:&str,id:&str,action:&str,body:Value)->Value {
    let response=request(h,cookie,id,action,body).await;
    let status=response.status(); assert_eq!(response.headers()["cache-control"],"no-store");assert_eq!(response.headers()["connection"],"close");
    let body=response.json::<Value>().await.unwrap();assert_eq!(status,200,"{body}");assert_eq!(body["data"]["account_id"],id);body["data"].clone()
}
async fn generation(h:&Harness,cookie:&str,id:&str)->Value {data(h,cookie,id,"catalog",json!({})).await["generation"].clone()}
async fn create(h:&Harness,cookie:&str,id:&str,mid:&str,title:&str,example:&str)->Value {
    let generation=generation(h,cookie,id).await;
    data(h,cookie,id,"create",json!({"generation":generation,"deck_id":"1","note_type_id":mid,"fields":{"Spanish":title,"English":"<b>untouched</b>","Example":example},"tags":["initial"]})).await
}
async fn page(h:&Harness,cookie:&str,id:&str,body:Value)->Value {data(h,cookie,id,"page",body).await}
async fn detail(h:&Harness,cookie:&str,id:&str,card:&Value)->Value {data(h,cookie,id,"detail",json!({"card_id":card["card_id"]})).await}
async fn native(h:&Harness,key:&str,method:&str,body:Value)->Value {
    let response=h.client.post(format!("{}/sync/{method}",h.base)).header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-browse","s":"browse001"}).to_string())
        .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap()).send().await.unwrap();
    let status=response.status();let bytes=response.bytes().await.unwrap();assert_eq!(status,200,"{method}");
    serde_json::from_slice(&zstd::stream::decode_all(bytes.as_ref()).unwrap()).unwrap()
}
async fn round(h:&Harness,key:&str,min:&Value,notes:u32,cards:u32,incoming:Option<Value>)->(Value,Value,Value) {
    let meta=native(h,key,"meta",json!({"v":11,"cv":"synthetic"})).await;
    let graves=native(h,key,"start",json!({"minUsn":min,"lnewer":false,"graves":null})).await;
    native(h,key,"applyChanges",json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await;
    let chunk=native(h,key,"chunk",json!({})).await;assert_eq!(chunk["done"],true);
    assert_eq!(native(h,key,"applyChunk",json!({"chunk":incoming.unwrap_or(json!({"done":true}))})).await,Value::Null);
    let counts=json!([[0,0,0],cards,notes,0,0,3,2,1]);
    assert_eq!(native(h,key,"sanityCheck2",json!({"client":counts})).await,json!({"status":"ok","c":counts,"s":counts}));
    assert!(native(h,key,"finish",json!({})).await.as_i64().unwrap()>0);
    (meta,graves,chunk)
}
#[tokio::test]
async fn field_examples_visible_text_sparse_card_keysets_and_exact_identities() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    for (title,example) in [("<b>el viaje</b>","Quiero aprovechar el viaje para visitar a mi hermana."),("aprovechar","Quiero aprovechar el día."),("la oportunidad","Hay que aprovechar la oportunidad.")] {create(&h,&cookie,id,"10",title,example).await;}
    let first=page(&h,&cookie,id,json!({"query":"APROVECHAR","limit":1})).await;
    assert_eq!(first["cards"][0]["title"],"el viaje");assert_eq!(first["cards"][0]["field"],"Example");
    assert_eq!(first["cards"][0]["excerpt"].as_array().unwrap().iter().filter(|f|f["matched"]==true).map(|f|f["text"].as_str().unwrap()).collect::<Vec<_>>(),["aprovechar"]);
    let mut cursor=first["next_cursor"].clone();let mut ids=vec![first["cards"][0]["card_id"].clone()];
    while !cursor.is_null(){let p=page(&h,&cookie,id,json!({"query":"APROVECHAR","limit":1,"cursor":cursor})).await;ids.extend(p["cards"].as_array().unwrap().iter().map(|c|c["card_id"].clone()));cursor=p["next_cursor"].clone();}
    assert_eq!(ids.len(),3);let scoped=page(&h,&cookie,id,json!({"query":"aprovechar","field":"Spanish","deck_id":"1"})).await;assert_eq!(scoped["cards"].as_array().unwrap().len(),1);assert_eq!(scoped["cards"][0]["title"],"aprovechar");
    assert!(page(&h,&cookie,id,json!({"query":"aprovechar","field":"Absent"})).await["cards"].as_array().unwrap().is_empty());
    create(&h,&cookie,id,"10","<img src='misleading.png'><script>var markup='<audio>misleading';</script><span hidden>misleading</span><span style='display:none'>misleading</span>Visible &amp; safe","[sound:misleading.mp3] <span title='misleading'>Shown</span>").await;
    assert!(page(&h,&cookie,id,json!({"query":"misleading"})).await["cards"].as_array().unwrap().is_empty());
    let literal=create(&h,&cookie,id,"10","[a.b] % _","literal").await;
    assert_eq!(page(&h,&cookie,id,json!({"query":"[A.B] % _"})).await["cards"].as_array().unwrap().len(),1);
    // Sparse deck matches beyond the 200-card inspection bound. Each empty
    // page carries progress instead of falsely announcing end-of-results.
    let db=schema::open(&current(&h,id),true).unwrap();
    let nid=literal["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    for i in 1..=405 {db.execute("INSERT INTO cards SELECT ?1,nid,2,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE nid=?2 LIMIT 1",params![i,nid]).unwrap();}
    db.execute("UPDATE cards SET did=1 WHERE id=405",[]).unwrap();
    let sparse=page(&h,&cookie,id,json!({"deck_id":"1","query":"[a.b]"})).await;assert_eq!(sparse["cards"],json!([]));assert!(sparse["next_cursor"].is_string());assert_eq!(sparse["examined_through"],"200");
    let next=page(&h,&cookie,id,json!({"deck_id":"1","query":"[a.b]","cursor":sparse["next_cursor"]})).await;assert_eq!(next["cards"],json!([]));assert!(next["next_cursor"].is_string());assert_eq!(next["examined_through"],"400");
    let last=page(&h,&cookie,id,json!({"deck_id":"1","query":"[a.b]","cursor":next["next_cursor"]})).await;assert!(last["cards"].as_array().unwrap().iter().any(|c|c["card_id"]=="405"));
    db.execute("INSERT INTO cards SELECT 9007199254740993,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data FROM cards WHERE id=405",[]).unwrap();
    let exact=data(&h,&cookie,id,"detail",json!({"card_id":"9007199254740993"})).await;assert_eq!(exact["card"]["card_id"],"9007199254740993");drop(db);h.stop().await;
}
#[tokio::test]
async fn study_deck_scope_uses_current_deck_tree_and_binds_continuations() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"10","Study inventory","literal scope query").await;
    let db=schema::open(&current(&h,id),true).unwrap();
    // Native separators and literal wildcard characters: neither display-name
    // prefixes nor LIKE patterns describe the study tree.
    db.execute("UPDATE decks SET name='Spanish_%' WHERE id=1",[]).unwrap();
    for (did,name) in [(3,"spanish_%\u{1f}Child"),(4,"Spanish_%\u{1f}Child\u{1f}Grandchild"),(6,"Spanish_%extra"),(7,"SpanishAX\u{1f}Child")] {
        db.execute("INSERT INTO decks SELECT ?1,?2,mtime_secs,usn,common,kind FROM decks WHERE id=1",params![did,name]).unwrap();
    }
    let filtered=ProtoBlob::new(DeckKindMessage::new(DeckKind::Filtered(Default::default()))).to_bytes().into_owned();
    db.execute("INSERT INTO decks SELECT 5,'Temporary',mtime_secs,usn,common,?1 FROM decks WHERE id=1",[filtered]).unwrap();
    let source:i64=db.query_row("SELECT id FROM cards LIMIT 1",[],|r|r.get(0)).unwrap();
    for (cid,did,odid,queue,flags) in [(1,1,0,0,0),(2,3,0,-1,3),(3,4,0,-2,0),(4,5,1,-1,3),(5,5,3,-3,0),(6,2,0,-1,0),(7,6,0,0,0),(8,7,0,0,0)] {
        db.execute("INSERT INTO cards SELECT ?1,nid,?2,ord,mod,usn,type,?4,due,ivl,factor,reps,lapses,left,odue,?3,?5,data FROM cards WHERE id=?6",params![cid,did,odid,queue,flags,source]).unwrap();
    }
    db.execute("DELETE FROM cards WHERE id=?1",[source]).unwrap();
    let ids=|p:&Value|p["cards"].as_array().unwrap().iter().map(|c|c["card_id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":"1"})).await),["1","2","3"]);
    assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":"3"})).await),["2","3"]);
    assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":"5"})).await),["4","5"]);
    // Ordinary Browse still selects the exact home deck, including cards
    // temporarily moved away; the two explicit scopes intersect if combined.
    assert_eq!(ids(&page(&h,&cookie,id,json!({"deck_id":"1"})).await),["1","4"]);
    assert_eq!(ids(&page(&h,&cookie,id,json!({"deck_id":"3"})).await),["2","5"]);
    assert_eq!(ids(&page(&h,&cookie,id,json!({"deck_id":"5"})).await),Vec::<String>::new());
    assert_eq!(ids(&page(&h,&cookie,id,json!({"deck_id":"1","study_deck_id":"5"})).await),["4"]);
    for (scope,suspended,buried) in [("1","2","3"),("5","4","5")] {
        assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":scope,"state":"suspended","flagged":true,"query":"SCOPE QUERY","field":"Example"})).await),[suspended]);
        assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":scope,"state":"buried"})).await),[buried]);
        assert!(ids(&page(&h,&cookie,id,json!({"study_deck_id":scope,"field":"Absent"})).await).is_empty());
    }
    let first=page(&h,&cookie,id,json!({"study_deck_id":"1","limit":1})).await;
    assert_eq!(ids(&first),["1"]);assert!(first["next_cursor"].is_string());
    assert_eq!(ids(&page(&h,&cookie,id,json!({"study_deck_id":"1","limit":1,"cursor":first["next_cursor"]})).await),["2"]);
    for scope in [json!({}),json!({"study_deck_id":"3"}),json!({"study_deck_id":"5"}),json!({"deck_id":"1"})] {
        let mut changed=scope;changed["limit"]=json!(1);changed["cursor"]=first["next_cursor"].clone();
        error(request(&h,&cookie,id,"page",changed).await,409,"browse_conflict").await;
    }
    for invalid in [json!(1),json!("bad"),json!("0")] {
        error(request(&h,&cookie,id,"page",json!({"study_deck_id":invalid})).await,400,"invalid_request").await;
    }
    drop(db);h.stop().await;
}

#[tokio::test]
async fn writes_siblings_stale_delete_and_current_usn_graves_reach_incremental_sync() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let key=native(&h,"","hostKey",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let created=create(&h,&cookie,id,"20","el viaje","Quiero aprovechar el viaje para visitar a mi hermana.").await;
    let p=page(&h,&cookie,id,json!({"query":"aprovechar"})).await;let cards=p["cards"].as_array().unwrap();assert_eq!(cards.len(),2);assert_ne!(cards[0]["card_id"],cards[1]["card_id"]);
    let d=detail(&h,&cookie,id,&cards[0]).await;assert_eq!(d["sibling_ids"].as_array().unwrap().len(),2);assert_eq!(d["card"]["template"],"Forward");assert_eq!(detail(&h,&cookie,id,&cards[1]).await["card"]["template"],"Reverse");
    let (base,g,chunk)=round(&h,&key,&json!(0),1,2,None).await;assert_eq!(g,json!({"cards":[],"notes":[],"decks":[]}));assert_eq!(chunk["cards"].as_array().unwrap().len(),2);assert_eq!(chunk["notes"][0][0].to_string(),created["note_id"].as_str().unwrap());
    let fresh=detail(&h,&cookie,id,&cards[0]).await;
    let edited=data(&h,&cookie,id,"edit",json!({"note_id":created["note_id"],"revision":fresh["note"]["revision"],"fields":{"Example":"Quiero aprovechar el viaje para ver a mi hermana."},"add_tags":["corrected"]})).await;
    let read=detail(&h,&cookie,id,&cards[1]).await;assert_eq!(read["note"]["fields"]["English"],"<b>untouched</b>");assert_eq!(read["note"]["revision"],edited["revision"]);
    error(request(&h,&cookie,id,"edit",json!({"note_id":created["note_id"],"revision":fresh["note"]["revision"],"fields":{"Example":"stale draft"}})).await,409,"browse_conflict").await;
    let (second,_,chunk)=round(&h,&key,&base["usn"],1,2,None).await;assert!(chunk["notes"][0][6].as_str().unwrap().contains("para ver"));assert_eq!(chunk["notes"][0][5]," corrected initial ");
    // A device correction in a real committing round invalidates an open web draft.
    let open=detail(&h,&cookie,id,&cards[0]).await;
    let mut device=chunk["notes"][0].as_array().unwrap().clone();device[3]=json!(i64::MAX/2);device[4]=json!(-1);device[6]=json!("el viaje\u{1f}<b>untouched</b>\u{1f}Device correction");
    round(&h,&key,&second["usn"],1,2,Some(json!({"done":true,"notes":[device]}))).await;
    error(request(&h,&cookie,id,"edit",json!({"note_id":created["note_id"],"revision":open["note"]["revision"],"fields":{"Example":"web draft"}})).await,409,"browse_conflict").await;
    let d=detail(&h,&cookie,id,&cards[0]).await;assert_eq!(d["note"]["fields"]["Example"],"Device correction");
    // Keep a stale grave for a reused identity: deletion must advance its USN.
    let db=schema::open(&current(&h,id),true).unwrap();let cid=cards[0]["card_id"].as_str().unwrap().parse::<i64>().unwrap();
    db.execute("INSERT INTO graves VALUES(?1,0,0)",[cid]).unwrap();
    let nid=created["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    db.execute("INSERT INTO graves VALUES(?1,1,0)",[nid]).unwrap();
    let old_usn:i64=db.query_row("SELECT usn FROM col",[],|r|r.get(0)).unwrap();
    // The same count with different sibling identities must invalidate confirmation.
    let other=cards[1]["card_id"].as_str().unwrap().parse::<i64>().unwrap();db.execute("UPDATE cards SET id=id+100 WHERE id=?1",[other]).unwrap();
    error(request(&h,&cookie,id,"delete",json!({"note_id":d["note"]["note_id"],"revision":d["note"]["revision"],"confirmation":d["confirmation"]})).await,409,"browse_conflict").await;
    let d=detail(&h,&cookie,id,&cards[0]).await;
    data(&h,&cookie,id,"delete",json!({"note_id":d["note"]["note_id"],"revision":d["note"]["revision"],"confirmation":d["confirmation"]})).await;
    assert_eq!(db.query_row("SELECT usn FROM graves WHERE oid=?1 AND type=0",[cid],|r|r.get::<_,i64>(0)).unwrap(),old_usn);
    assert_eq!(db.query_row("SELECT usn FROM graves WHERE oid=?1 AND type=1",[nid],|r|r.get::<_,i64>(0)).unwrap(),old_usn);
    let (_,graves,chunk)=round(&h,&key,&json!(old_usn),0,0,None).await;
    assert_eq!(graves["cards"].as_array().unwrap().len(),2);assert_eq!(graves["notes"][0].to_string(),created["note_id"].as_str().unwrap());assert!(chunk["notes"].as_array().unwrap().is_empty());
    assert!(page(&h,&cookie,id,json!({})).await["cards"].as_array().unwrap().is_empty());drop(db);h.stop().await;
}
#[tokio::test]
async fn strict_account_binding_epoch_publication_and_session_revalidation() {
    let h=Harness::new().await;let root=h.setup().await;let id=root["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let member=h.member(&cookie,"browse.member").await;let other=member["id"].as_str().unwrap();let member_cookie=h.login("browse.member",PASSWORD).await;
    let created=create(&h,&cookie,id,"10","Private synthetic","example").await;
    for (action,body) in [
        ("catalog",json!({})), ("page",json!({})), ("page",json!({"study_deck_id":"1"})), ("detail",json!({"card_id":"1"})),
        ("create",json!({"generation":"g","deck_id":"1","note_type_id":"10","fields":{}})),
        ("edit",json!({"note_id":"1","revision":"r","fields":{}})),
        ("delete",json!({"note_id":"1","revision":"r","confirmation":"c"})),
        ("suspend",json!({"card_id":"1","revision":"r","suspended":true})),
    ] {
        error(h.post(&format!("/api/me/browse/{action}"),body.clone(),None).await,401,"authentication_failed").await;
        error(h.post(&format!("/api/me/browse/{action}"),body.clone(),Some(&cookie)).await,400,"invalid_request").await;
        error(request(&h,&member_cookie,id,action,body).await,409,"stale_authority").await;
    }
    assert!(page(&h,&member_cookie,other,json!({})).await["cards"].as_array().unwrap().is_empty());
    let card=page(&h,&cookie,id,json!({})).await["cards"][0].clone();
    error(request(&h,&member_cookie,other,"detail",json!({"card_id":card["card_id"]})).await,404,"route_not_found").await;
    let selected=detail(&h,&cookie,id,&card).await;
    error(request(&h,&member_cookie,other,"suspend",json!({"card_id":card["card_id"],"revision":selected["card_revision"],"suspended":true})).await,409,"browse_conflict").await;
    assert_eq!(detail(&h,&cookie,id,&card).await["card"]["state"],"new");
    for header in ["bad".to_owned(),format!("{id},{id}")] {
        let response=h.client.post(format!("{}/api/me/browse/page",h.base)).header("origin",ORIGIN).header("cookie",&cookie).header("X-Meguri-Expected-Account",header).json(&json!({})).send().await.unwrap();error(response,400,"invalid_request").await;
    }
    let duplicate=h.client.post(format!("{}/api/me/browse/page",h.base)).header("origin",ORIGIN).header("cookie",&cookie).header("X-Meguri-Expected-Account",id).header("X-Meguri-Expected-Account",id).json(&json!({})).send().await.unwrap();error(duplicate,400,"invalid_request").await;
    error(h.post("/api/me/browse/page?account=x",json!({}),Some(&cookie)).await,400,"invalid_request").await;
    let raw=h.client.post(format!("{}/api/me/browse/page",h.base)).header("origin",ORIGIN).header("cookie",&cookie).header("content-type","application/json").body("{\"query\":\"a\",\"query\":\"b\"}").send().await.unwrap();error(raw,400,"invalid_request").await;
    let before_replacement=detail(&h,&cookie,id,&card).await;
    let old_generation=generation(&h,&cookie,id).await;
    let stale_create=json!({"generation":old_generation,"deck_id":"1","note_type_id":"10","fields":{"Spanish":"Must not appear"}});
    let path=current(&h,id);schema::checkpoint(&schema::open(&path,true).unwrap()).unwrap();let bytes=std::fs::read(&path).unwrap();
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let upload=h.client.post(format!("{}/sync/upload",h.base)).header("anki-sync",json!({"v":11,"k":key,"c":"synthetic","s":"replace"}).to_string()).body(zstd::stream::encode_all(bytes.as_slice(),0).unwrap()).send().await.unwrap();assert_eq!(upload.status(),200);assert_eq!(zstd::stream::decode_all(upload.bytes().await.unwrap().as_ref()).unwrap(),b"OK");
    error(request(&h,&cookie,id,"create",stale_create).await,409,"browse_conflict").await;
    error(request(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":before_replacement["card_revision"],"suspended":true})).await,409,"browse_conflict").await;
    let member_generation=generation(&h,&member_cookie,other).await;
    h.post(&format!("/api/admin/accounts/{other}/reset-data"),json!({}),Some(&cookie)).await.error_for_status().unwrap();
    error(request(&h,&member_cookie,other,"create",json!({"generation":member_generation,"deck_id":"1","note_type_id":"10","fields":{"Spanish":"stale epoch"}})).await,409,"browse_conflict").await;
    // Expire this synthetic session after SQL work and before COMMIT. The
    // final synchronous authority read must see durable expiry and roll back.
    let d=detail(&h,&cookie,id,&card).await;let pause=h.service.hooks.arm("browse_before_completion");
    let action=request(&h,&cookie,id,"edit",json!({"note_id":created["note_id"],"revision":d["note"]["revision"],"fields":{"Example":"must roll back"}}));
    let expire=async {
        pause.arrived().await;
        let c=rusqlite::Connection::open(h.database()).unwrap();
        c.execute("UPDATE credentials SET expires_at=0 WHERE account_id=?1 AND kind='session'",[id]).unwrap();
        pause.resume();
    };
    let (response,())=tokio::join!(action,expire);error(response,401,"authentication_failed").await;
    let cookie=h.login("root.admin",PASSWORD).await;assert_eq!(detail(&h,&cookie,id,&card).await["note"]["fields"]["Example"],"example");
    h.stop().await;
}

#[tokio::test]
async fn continuation_binding_and_active_native_writer_refuse_without_retiring_sync() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"20","siblings","literal [a.b]").await;
    let p=page(&h,&cookie,id,json!({"limit":1})).await;
    error(request(&h,&cookie,id,"page",json!({"limit":1,"query":"other","cursor":p["next_cursor"]})).await,409,"browse_conflict").await;
    let d=detail(&h,&cookie,id,&p["cards"][0]).await;
    data(&h,&cookie,id,"edit",json!({"note_id":d["note"]["note_id"],"revision":d["note"]["revision"],"fields":{"Example":"changed"}})).await;
    error(request(&h,&cookie,id,"page",json!({"limit":1,"cursor":p["next_cursor"]})).await,409,"browse_conflict").await;
    error(h.client.post(format!("{}/api/me/browse/page",h.base)).header("cookie",&cookie).json(&json!({})).send().await.unwrap(),403,"origin_rejected").await;
    error(h.client.post(format!("{}/api/me/browse/page",h.base)).header("cookie",&cookie).header("origin",ORIGIN).header("content-type","text/plain").body("{}").send().await.unwrap(),415,"unsupported_content_type").await;
    error(request(&h,&cookie,id,"catalog",json!({"account_id":id})).await,400,"invalid_request").await;
    let key=native(&h,"","hostKey",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    native(&h,&key,"start",json!({"minUsn":0,"lnewer":false,"graves":null})).await;
    let generation=generation(&h,&cookie,id).await;
    error(request(&h,&cookie,id,"create",json!({"generation":generation,"deck_id":"1","note_type_id":"10","fields":{"Spanish":"busy"}})).await,409,"busy").await;
    error(request(&h,&cookie,id,"suspend",json!({"card_id":d["card"]["card_id"],"revision":d["card_revision"],"suspended":true})).await,409,"busy").await;
    assert_eq!(page(&h,&cookie,id,json!({})).await["cards"].as_array().unwrap().len(),2);
    // The retained native round is still healthy and explicitly aborts.
    assert_eq!(native(&h,&key,"abort",json!({})).await,Value::Null);
    create(&h,&cookie,id,"10","after abort","works").await;
    h.stop().await;
}
#[tokio::test]
async fn sign_out_serializes_with_browser_collection_commit() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"10","Sign out ordering","before").await;
    let p=page(&h,&cookie,id,json!({})).await;let d=detail(&h,&cookie,id,&p["cards"][0]).await;
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let a=h.service.validate_hostkey(&key).await.unwrap();let barrier=h.service.publication_barrier(&a).await.unwrap();
    let pause=h.service.hooks.arm("browse_before_completion");
    let write=request(&h,&cookie,id,"edit",json!({"note_id":d["note"]["note_id"],"revision":d["note"]["revision"],"fields":{"Example":"committed before sign-out"}}));
    let logout=async {
        pause.arrived().await;
        let service=h.service.clone();let token=cookie.split_once('=').unwrap().1.to_owned();
        let action=tokio::spawn(async move {service.logout(&token).await});
        tokio::time::timeout(std::time::Duration::from_secs(10),barrier.browser_commit_waiter_pending()).await.unwrap();
        pause.resume();action.await.unwrap().unwrap();
    };
    let (response,())=tokio::join!(write,logout);assert_eq!(response.status(),200);
    error(request(&h,&cookie,id,"page",json!({})).await,401,"authentication_failed").await;
    let cookie=h.login("root.admin",PASSWORD).await;assert_eq!(detail(&h,&cookie,id,&p["cards"][0]).await["note"]["fields"]["Example"],"committed before sign-out");
    h.stop().await;
}

#[tokio::test]
async fn browse_projection_passes_mcp_caps_and_large_unchecked_cards_do_not_block_later_matches() {
    let h = Harness::new().await;
    let account = h.setup().await;
    let id = account["id"].as_str().unwrap();
    let cookie = h.login("root.admin", PASSWORD).await;
    seed(&h, id);
    let projected = create(&h, &cookie, id, "10", "Searchable imported note", "before").await;
    let oversized = create(&h, &cookie, id, "10", "Large imported note", "before").await;
    let later = create(&h, &cookie, id, "10", "Later ordinary match", "A café with 3 < 5 and 7 > 6.").await;
    let db = schema::open(&current(&h, id), true).unwrap();
    // Synthetic sync-imported sizes: over MCP's text/object limits, then over
    // Browse's bounded text projection. No full note/hash read is needed here.
    let fields = format!("Searchable imported note\u{1f}untouched\u{1f}{} café", "x".repeat(140_000));
    db.execute("UPDATE notes SET flds=?1,data=?2 WHERE id=?3", params![fields, "opaque".repeat(100_000), projected["note_id"].as_str().unwrap().parse::<i64>().unwrap()]).unwrap();
    let fields = format!("Large imported note\u{1f}untouched\u{1f}{}", "x".repeat(2 * 1024 * 1024));
    db.execute("UPDATE notes SET flds=?1 WHERE id=?2", params![fields, oversized["note_id"].as_str().unwrap().parse::<i64>().unwrap()]).unwrap();
    let all = page(&h, &cookie, id, json!({})).await;
    assert_eq!(all["cards"].as_array().unwrap().len(), 3);
    assert!(all["cards"][1]["unavailable"].as_str().unwrap().contains("not searched"));
    let first = page(&h, &cookie, id, json!({"query":"CAFÉ","limit":1})).await;
    assert_eq!(first["cards"][0]["note_id"], projected["note_id"]);
    let unchecked = page(&h, &cookie, id, json!({"query":"CAFÉ","limit":1,"cursor":first["next_cursor"]})).await;
    assert_eq!(unchecked["cards"][0]["note_id"], oversized["note_id"]);
    assert!(unchecked["cards"][0]["unavailable"].is_string());
    assert!(unchecked["next_cursor"].is_string());
    let last = page(&h, &cookie, id, json!({"query":"CAFÉ","limit":1,"cursor":unchecked["next_cursor"]})).await;
    assert_eq!(last["cards"][0]["note_id"], later["note_id"]);
    assert!(last["next_cursor"].is_null());
    let comparisons = page(&h, &cookie, id, json!({"query":"3 < 5 and 7 > 6"})).await;
    assert!(comparisons["cards"].as_array().unwrap().iter().any(|card|card["note_id"] == later["note_id"]));
    // A known missing field excludes even an unchecked oversized note. When
    // the field exists, preserve the explicit uncertainty rather than hiding it.
    for query in ["", "CAFÉ"] {
        let absent = page(&h, &cookie, id, json!({"query":query,"field":"Front"})).await;
        assert_eq!(absent["cards"], json!([]));
        assert!(absent["next_cursor"].is_null());
        let present = page(&h, &cookie, id, json!({"query":query,"field":"Example"})).await;
        let unchecked = present["cards"].as_array().unwrap().iter().find(|card|card["note_id"] == oversized["note_id"]).unwrap();
        assert!(unchecked["unavailable"].as_str().unwrap().contains("not searched"));
    }
    drop(db);
    h.stop().await;
}

#[tokio::test]
async fn sign_out_uses_ordinary_metadata_wait_and_remains_idempotent_without_publication() {
    let h = Harness::new().await;
    h.setup().await;
    let cookie = h.login("root.admin", PASSWORD).await;
    let (_, key) = h.service.native_login(IP, "root.admin", PASSWORD.into()).await.unwrap();
    let native = h.service.validate_hostkey(&key).await.unwrap();
    let barrier = h.service.publication_barrier(&native).await.unwrap();
    let held_publication = barrier.enter().await;
    let token = cookie.split_once('=').unwrap().1.to_owned();
    let service = h.service.clone();
    let original = token.clone();
    let pause = h.service.hooks.arm("browser_logout_before_revocation");
    let mut logout = tokio::spawn(async move { service.logout(&original).await });
    pause.arrived().await;
    let writer = rusqlite::Connection::open(h.database()).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    pause.resume();
    assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut logout).await.is_err(), "sign-out must wait for the ordinary metadata writer");
    writer.execute_batch("ROLLBACK").unwrap();
    logout.await.unwrap().unwrap();
    h.service.logout(&token).await.unwrap();
    drop(held_publication);
    error(request(&h, &cookie, native.account_id(), "page", json!({})).await, 401, "authentication_failed").await;
    h.stop().await;
}

#[tokio::test]
async fn browse_metadata_projection_skips_large_opaque_blobs_and_advances_past_unavailable_items() {
    let h=Harness::new().await; let account=h.setup().await; let id=account["id"].as_str().unwrap();
    let cookie=h.login("root.admin",PASSWORD).await; seed(&h,id);
    let large=create(&h,&cookie,id,"10","needle first","bounded example").await;
    let damaged=create(&h,&cookie,id,"10","needle damaged","damaged metadata").await;
    let ordinary=create(&h,&cookie,id,"20","needle ordinary","later matching example").await;
    let db=schema::open(&current(&h,id),true).unwrap();
    let big="generated metadata ".repeat(40_000);
    let mut config=NotetypeConfig::default(); config.css=big.clone(); config.sort_field_idx=2;
    db.execute("UPDATE notetypes SET config=?1 WHERE id=10",[ProtoBlob::new(config).to_bytes().as_ref()]).unwrap();
    let mut template=TemplateConfig::default(); template.q_format=big.clone();
    db.execute("UPDATE templates SET name=?1,config=?2 WHERE ntid=10",params!["Template label ".repeat(30),ProtoBlob::new(template).to_bytes().as_ref()]).unwrap();
    let mut normal=NormalDeck::default();normal.config_id=1;normal.description=big.clone();
    let kind=ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned();
    db.execute("UPDATE decks SET name=?1,common=?2,kind=?3 WHERE id=1",params!["Deck label ".repeat(30),vec![0u8;600_000],kind]).unwrap();
    db.execute("INSERT INTO notetypes VALUES(5,'Broken type',0,0,x'1aff')",[]).unwrap();
    db.execute("INSERT INTO notetypes VALUES(6,?1,0,0,x'')",["oversized label".repeat(50_000)]).unwrap();
    db.execute("INSERT INTO decks VALUES(3,'Broken deck',0,0,x'',x'0aff')",[]).unwrap();
    let large_id=large["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    let damaged_id=damaged["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    db.execute("UPDATE notes SET mid=5 WHERE id=?1",[damaged_id]).unwrap();
    db.execute("UPDATE cards SET id=10 WHERE nid=?1",[large_id]).unwrap();
    db.execute("UPDATE cards SET id=20 WHERE nid=?1",[damaged_id]).unwrap();
    let ordinary_id=ordinary["note_id"].as_str().unwrap().parse::<i64>().unwrap();
    db.execute("UPDATE cards SET id=30+ord,did=2 WHERE nid=?1",[ordinary_id]).unwrap();
    // Browse ignores CSS/template/deck payloads even when they exceed MCP's cap.
    let first=page(&h,&cookie,id,json!({"query":"needle","limit":1})).await;
    assert_eq!(first["cards"][0]["card_id"],"10"); assert_eq!(first["cards"][0]["title"],"bounded example");
    assert!(first["cards"][0]["unavailable"].is_null());
    for label in ["deck","template","title"] {assert!(first["cards"][0][label].as_str().unwrap().chars().count()<=121);}
    let broken=page(&h,&cookie,id,json!({"query":"needle","limit":1,"cursor":first["next_cursor"]})).await;
    assert_eq!(broken["cards"][0]["card_id"],"20"); assert_eq!(broken["cards"][0]["note_id"],damaged["note_id"]);
    assert!(broken["cards"][0]["unavailable"].as_str().unwrap().contains("not searched"));
    let later=page(&h,&cookie,id,json!({"query":"needle","limit":1,"cursor":broken["next_cursor"]})).await;
    assert_eq!(later["cards"][0]["note_id"],ordinary["note_id"]);
    // A browser detail cannot use an over-cap MCP revision, but reports its
    // exact identity explicitly. Ordinary direct editing remains available.
    let direct=data(&h,&cookie,id,"detail",json!({"card_id":"10"})).await;
    assert_eq!(direct["card"]["card_id"],"10");assert!(direct["card"]["unavailable"].as_str().unwrap().contains("Note"));assert!(direct["note"].is_null());
    let direct=data(&h,&cookie,id,"detail",json!({"card_id":"20"})).await;assert!(direct["card"]["unavailable"].is_string());
    let direct=data(&h,&cookie,id,"detail",json!({"card_id":"30"})).await;assert_eq!(direct["note"]["note_id"],ordinary["note_id"]);
    // Small catalog pages advance through corrupt entries and bounded labels.
    let mut cursor=Value::Null;let mut decks=vec![];let mut types=vec![];
    loop {
        let mut input=json!({"limit":1});if !cursor.is_null(){input["cursor"]=cursor;}
        let catalog=data(&h,&cookie,id,"catalog",input).await;
        decks.extend(catalog["decks"].as_array().unwrap().iter().cloned());types.extend(catalog["note_types"].as_array().unwrap().iter().cloned());
        cursor=catalog["next_cursor"].clone();if cursor.is_null(){break;}
    }
    assert_eq!(decks.iter().map(|d|d["deck_id"].as_str().unwrap()).collect::<Vec<_>>(),vec!["1","2","3"]);
    assert_eq!(types.iter().map(|t|t["note_type_id"].as_str().unwrap()).collect::<Vec<_>>(),vec!["5","6","10","20","30"]);
    assert!(decks.iter().find(|d|d["deck_id"]=="3").unwrap()["unavailable"].is_string());
    assert!(types.iter().find(|t|t["note_type_id"]=="5").unwrap()["unavailable"].is_string());
    assert!(types.iter().find(|t|t["note_type_id"]=="6").unwrap()["name"].as_str().unwrap().contains("6"));
    assert_eq!(types.iter().find(|t|t["note_type_id"]=="10").unwrap()["field_names"],json!(["Spanish","English","Example"]));
    for item in decks.iter().chain(types.iter()) {assert!(item["name"].as_str().unwrap().chars().count()<=121);}
    // Malformed field content is local uncertainty; an actual missing table
    // remains a database failure, rather than an unavailable/exhausted page.
    db.execute("UPDATE notes SET flds=CAST(x'ff' AS TEXT) WHERE id=?1",[large_id]).unwrap();
    assert!(page(&h,&cookie,id,json!({"limit":1})).await["cards"][0]["unavailable"].is_string());
    db.execute("DROP TABLE templates",[]).unwrap();
    error(request(&h,&cookie,id,"page",json!({})).await,503,"storage_unavailable").await;
    drop(db);h.stop().await;
}

#[tokio::test]
async fn state_filters_are_disjoint_and_bind_sparse_continuations_before_text_projection() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"10","State fixture","literal state query").await;
    let db=schema::open(&current(&h,id),true).unwrap();
    let source:i64=db.query_row("SELECT id FROM cards LIMIT 1",[],|r|r.get(0)).unwrap();
    // Low-byte decoding, relearning, both burial kinds and flagged inactive
    // cards must agree with the state returned in the list and detail.
    for (cid,kind,queue,flags,state) in [(1_i64,0,0,0,"new"),(2,1,1,0,"learning"),(3,3,3,0,"learning"),(4,2,2,0,"review"),(5,2,-1,5,"suspended"),(6,2,-2,0,"buried"),(7,0,-3,0,"buried"),(8,256,256,0,"new")] {
        db.execute("INSERT INTO cards SELECT ?1,nid,did,ord,mod,usn,?2,?3,due,ivl,factor,reps,lapses,left,odue,odid,?4,data FROM cards WHERE id=?5",params![cid,kind,queue,flags,source]).unwrap();
        let d=data(&h,&cookie,id,"detail",json!({"card_id":cid.to_string()})).await;
        assert_eq!(d["card"]["state"],state);assert_eq!(d["lapses"],0);assert!(d["card_revision"].is_string());
    }
    // A state this server does not know hides that card's content, not the page.
    db.execute("UPDATE cards SET type=9,queue='synthetic' WHERE id=?1",[source]).unwrap();
    let p=page(&h,&cookie,id,json!({})).await;let rows=p["cards"].as_array().unwrap();
    assert_eq!(rows.len(),9);
    assert_eq!(rows.iter().filter(|row|row["unavailable"].is_string()).map(|row|row["card_id"].as_str().unwrap()).collect::<Vec<_>>(),[source.to_string()]);
    assert_eq!(page(&h,&cookie,id,json!({"state":"new"})).await["cards"].as_array().unwrap().len(),2);
    db.execute("DELETE FROM cards WHERE id=?1",[source]).unwrap();
    for (state,count) in [("new",2),("learning",2),("review",1),("suspended",1),("buried",2)] {
        let p=page(&h,&cookie,id,json!({"state":state,"deck_id":"1","query":"STATE QUERY","field":"Example"})).await;
        let rows=p["cards"].as_array().unwrap();assert_eq!(rows.len(),count);
        assert!(rows.iter().all(|row|row["state"]==state));
    }
    assert_eq!(page(&h,&cookie,id,json!({"flagged":true})).await["cards"][0]["card_id"],"5");
    assert!(page(&h,&cookie,id,json!({"flagged":true,"state":"new"})).await["cards"].as_array().unwrap().is_empty());
    for state in [json!("all"),json!("flagged"),json!("relearning"),json!(1)] {
        error(request(&h,&cookie,id,"page",json!({"state":state})).await,400,"invalid_request").await;
    }
    let p=page(&h,&cookie,id,json!({"state":"new","limit":1})).await;
    error(request(&h,&cookie,id,"page",json!({"state":"review","limit":1,"cursor":p["next_cursor"]})).await,409,"browse_conflict").await;
    error(request(&h,&cookie,id,"page",json!({"state":"new","flagged":true,"limit":1,"cursor":p["next_cursor"]})).await,409,"browse_conflict").await;
    // A sparse state filter advances even when no text has been inspected.
    for cid in 9..=405 {db.execute("INSERT INTO cards SELECT ?1,nid,did,ord,mod,usn,0,0,due,ivl,factor,reps,lapses,left,odue,odid,0,data FROM cards WHERE id=1",[cid]).unwrap();}
    db.execute("UPDATE cards SET queue=-1 WHERE id=405",[]).unwrap();
    let p=page(&h,&cookie,id,json!({"state":"suspended","limit":1})).await;
    assert_eq!(p["cards"][0]["card_id"],"5");
    let p=page(&h,&cookie,id,json!({"state":"suspended","limit":1,"cursor":p["next_cursor"]})).await;
    assert_eq!(p["cards"],json!([]));assert_eq!(p["examined_through"],"205");
    let p=page(&h,&cookie,id,json!({"state":"suspended","limit":1,"cursor":p["next_cursor"]})).await;
    assert_eq!(p["cards"][0]["card_id"],"405");
    assert_eq!(h.client.get(format!("{}/browse?deck_id=1&state=suspended",h.base)).send().await.unwrap().status(),200);
    drop(db);h.stop().await;
}

#[tokio::test]
async fn suspension_uses_selected_card_revision_and_sync_stamps_and_preserves_every_other_member() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"20","Suspend fixture","preserved note").await;
    let cards=page(&h,&cookie,id,json!({})).await["cards"].as_array().unwrap().clone();let card=&cards[0];
    let cid=card["card_id"].as_str().unwrap().parse::<i64>().unwrap();
    let db=schema::open(&current(&h,id),true).unwrap();
    // Normal sync supports opaque custom data, but rejects unknown top-level keys.
    db.execute("UPDATE cards SET type=3,queue=3,due=1000000000,ivl=12,factor=2300,reps=9,lapses=4,left=2002,odue=42,odid=2,flags=197,data=?1 WHERE id=?2",params![r#"{"cd":"{\"future\":true}"}"#,cid]).unwrap();
    let untouched=||->Vec<String> {
        ["SELECT group_concat(quote(id)||':'||quote(mod)||':'||quote(usn)||':'||quote(flds)||':'||quote(tags)) FROM notes",
         "SELECT group_concat(quote(id)||':'||quote(mod)||':'||quote(usn)||':'||quote(queue)) FROM cards WHERE id!=?1",
         "SELECT group_concat(quote(nid)||':'||quote(did)||':'||quote(ord)||':'||quote(type)||':'||quote(due)||':'||quote(ivl)||':'||quote(factor)||':'||quote(reps)||':'||quote(lapses)||':'||quote(left)||':'||quote(odue)||':'||quote(odid)||':'||quote(flags)||':'||quote(data)) FROM cards WHERE id=?1"]
            .iter().enumerate().map(|(i,sql)| if i==0 {db.query_row(sql,[],|r|r.get(0)).unwrap()} else {db.query_row(sql,[cid],|r|r.get(0)).unwrap()}).collect()
    };
    let original=untouched();
    let before=detail(&h,&cookie,id,card).await;assert_eq!(before["lapses"],4);
    let old_usn:i64=db.query_row("SELECT usn FROM col",[],|r|r.get(0)).unwrap();
    let old_mod:i64=db.query_row("SELECT mod FROM cards WHERE id=?1",[cid],|r|r.get(0)).unwrap();
    for origin in [None,Some("https://foreign.invalid")] {
        let request=h.client.post(format!("{}/api/me/browse/suspend",h.base)).header("cookie",&cookie).header("X-Meguri-Expected-Account",id).json(&json!({"card_id":card["card_id"],"revision":before["card_revision"],"suspended":true}));
        let request=if let Some(origin)=origin {request.header("origin",origin)}else{request};
        error(request.send().await.unwrap(),403,"origin_rejected").await;
    }
    let reply=data(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":before["card_revision"],"suspended":true})).await;
    assert_eq!(reply["state"],"suspended");assert_ne!(reply["revision"],before["card_revision"]);assert_eq!(untouched(),original);
    let stamps:(i64,i64,i64)=db.query_row("SELECT c.queue,c.mod,c.usn FROM cards c WHERE id=?1",[cid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(stamps.0,-1);assert!(stamps.1>old_mod);assert_eq!(stamps.2,old_usn);
    assert_eq!(db.query_row("SELECT usn FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),old_usn+1);
    error(request(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":before["card_revision"],"suspended":false})).await,409,"browse_conflict").await;
    // An identical desired state with the fresh revision is a validated no-op.
    data(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":reply["revision"],"suspended":true})).await;
    assert_eq!(db.query_row("SELECT usn FROM col",[],|r|r.get::<_,i64>(0)).unwrap(),old_usn+1);
    let key=native(&h,"","hostKey",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let (_,_,chunk)=round(&h,&key,&json!(old_usn),1,2,None).await;
    assert_eq!(chunk["cards"][0][0].to_string(),card["card_id"].as_str().unwrap());assert_eq!(chunk["cards"][0][7],-1);
    let fresh=detail(&h,&cookie,id,card).await;
    data(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":fresh["card_revision"],"suspended":false})).await;
    assert_eq!(db.query_row("SELECT queue FROM cards WHERE id=?1",[cid],|r|r.get::<_,i64>(0)).unwrap(),3);assert_eq!(untouched(),original);
    // Schedule changes without a note change invalidate the selected-card token.
    let stale=detail(&h,&cookie,id,card).await;db.execute("UPDATE cards SET reps=reps+1 WHERE id=?1",[cid]).unwrap();
    error(request(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":stale["card_revision"],"suspended":true})).await,409,"browse_conflict").await;
    // Browse also preserves unknown JSON locally, outside the normal-sync round.
    db.execute("UPDATE cards SET data=?1 WHERE id=?2",params!["{\"future\":true}",cid]).unwrap();
    let unknown=untouched();
    for suspended in [true,false] {
        let fresh=detail(&h,&cookie,id,card).await;
        data(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":fresh["card_revision"],"suspended":suspended})).await;
        assert_eq!(db.query_row("SELECT queue FROM cards WHERE id=?1",[cid],|r|r.get::<_,i64>(0)).unwrap(),if suspended {-1} else {3});assert_eq!(untouched(),unknown);
    }
    // A non-text opaque card payload is also preserved by the point write.
    db.execute("UPDATE cards SET data=?1 WHERE id=?2",params![b"opaque bytes".as_slice(),cid]).unwrap();
    for (kind,due,queue) in [(0,1,0),(2,20,2),(1,1000000000,3),(3,1000000001,1)] {
        db.execute("UPDATE cards SET type=?1,queue=-1,due=?2 WHERE id=?3",params![kind,due,cid]).unwrap();
        let fresh=detail(&h,&cookie,id,card).await;
        data(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":fresh["card_revision"],"suspended":false})).await;
        assert_eq!(db.query_row("SELECT queue FROM cards WHERE id=?1",[cid],|r|r.get::<_,i64>(0)).unwrap(),queue);
        assert_eq!(db.query_row("SELECT data FROM cards WHERE id=?1",[cid],|r|r.get::<_,Vec<u8>>(0)).unwrap(),b"opaque bytes");
    }
    drop(db);h.stop().await;
}

#[tokio::test]
async fn suspension_rechecks_browser_authority_before_commit() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    create(&h,&cookie,id,"10","Authority fixture","before").await;
    let card=page(&h,&cookie,id,json!({})).await["cards"][0].clone();let d=detail(&h,&cookie,id,&card).await;
    let pause=h.service.hooks.arm("browse_before_completion");
    let action=request(&h,&cookie,id,"suspend",json!({"card_id":card["card_id"],"revision":d["card_revision"],"suspended":true}));
    let expire=async {pause.arrived().await;let c=rusqlite::Connection::open(h.database()).unwrap();c.execute("UPDATE credentials SET expires_at=0 WHERE account_id=?1 AND kind='session'",[id]).unwrap();pause.resume();};
    let (response,())=tokio::join!(action,expire);error(response,401,"authentication_failed").await;
    let cookie=h.login("root.admin",PASSWORD).await;assert_eq!(detail(&h,&cookie,id,&card).await["card"]["state"],"new");h.stop().await;
}
