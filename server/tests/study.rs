// SPDX-License-Identifier: MIT
//! W14 against real HTTP, credentials, collection files, receipt files and sync.
#![cfg(feature="test-hooks")]
use crate::support;
use support::*;
use meguri_sync_server::collection::schema;
use meguri_model::proto::{ProtoBlob,deck::{DeckCommon,DeckKind,DeckKindMessage,NormalDeck},deck_config::DeckConfigMessage,notetype::{NotetypeConfig,FieldConfig,TemplateConfig}};
use rusqlite::params;
use serde_json::{Value,json};
use std::{path::PathBuf,os::unix::fs::PermissionsExt};
pub(crate) fn path(h:&Harness,id:&str)->PathBuf {
    let dir=h.path().join("state/accounts").join(id);
    let pointer=std::fs::read_to_string(dir.join("current-collection")).unwrap();
    let generation=pointer.lines().find_map(|s|s.strip_prefix("generation=")).unwrap();
    dir.join("generations").join(generation).join("collection.anki2")
}
pub(crate) fn seed(h:&Harness,id:&str) {
    let mut c=schema::open(&path(h,id),true).unwrap();let tx=c.transaction().unwrap();
    let mut normal=NormalDeck::default();normal.config_id=1;
    tx.execute("INSERT INTO decks VALUES(1,'Generated deck',0,0,?1,?2)",params![ProtoBlob::new(DeckCommon::default()).to_bytes().into_owned(),ProtoBlob::new(DeckKindMessage::new(DeckKind::Normal(normal))).to_bytes().into_owned()]).unwrap();
    let mut preset=DeckConfigMessage::default();preset.new_per_day=20;preset.reviews_per_day=200;preset.desired_retention=0.9;preset.historical_retention=0.9;preset.maximum_review_interval=36500;preset.minimum_lapse_interval=1;preset.cap_answer_time_to_secs=60;preset.initial_ease=2.5;preset.easy_multiplier=1.3;preset.hard_multiplier=1.2;preset.interval_multiplier=1.0;preset.graduating_interval_good=1;preset.graduating_interval_easy=4;
    tx.execute("INSERT INTO deck_config VALUES(1,'Generated preset',0,0,?1)",[ProtoBlob::new(preset).to_bytes().into_owned()]).unwrap();
    tx.execute("INSERT INTO notetypes VALUES(10,'Generated type',0,0,?1)",[ProtoBlob::new(NotetypeConfig::default()).to_bytes().into_owned()]).unwrap();
    for (ord,name) in [(0,"Prompt"),(1,"Response")] {tx.execute("INSERT INTO fields VALUES(10,?1,?2,?3)",params![ord,name,ProtoBlob::new(FieldConfig::default()).to_bytes().into_owned()]).unwrap();}
    let mut template=TemplateConfig::default();template.q_format="{{Prompt}}".into();template.a_format="{{FrontSide}}<hr>{{Response}}".into();
    tx.execute("INSERT INTO templates VALUES(10,0,'Generated card',0,0,?1)",[ProtoBlob::new(template).to_bytes().into_owned()]).unwrap();
    for (cid,nid) in [(101,11),(102,12)] {
        tx.execute("INSERT INTO notes VALUES(?1,?2,10,0,0,'',?3,'Generated prompt',0,0,'')",params![nid,format!("generated-{nid}"),format!("Generated prompt {nid} <img src=\"diagram.svg\">\u{1f}Generated response")]).unwrap();
        tx.execute("INSERT INTO cards VALUES(?1,?2,1,0,0,0,0,0,?1,0,2500,0,0,0,0,0,0,'{}')",params![cid,nid]).unwrap();
    }
    for (key,value) in [("creationOffset","0"),("rollover","4"),("nextPos","103")] {tx.execute("INSERT INTO config VALUES(?1,0,0,?2)",params![key,value.as_bytes()]).unwrap();}
    tx.commit().unwrap();
}
pub(crate) async fn request(h:&Harness,cookie:&str,id:&str,name:&str,body:Value)->reqwest::Response {
    h.client.post(format!("{}/api/me/study/{name}",h.base)).header("origin",ORIGIN).header("cookie",cookie).header("X-Meguri-Expected-Account",id).json(&body).send().await.unwrap()
}
pub(crate) async fn data(h:&Harness,cookie:&str,id:&str,name:&str,body:Value)->Value {
    let r=request(h,cookie,id,name,body).await;let status=r.status();
    assert_eq!(r.headers()["cache-control"],"no-store");assert_eq!(r.headers()["connection"],"close");
    let v=r.json::<Value>().await.unwrap();assert_eq!(status,200,"{v}");v["data"].clone()
}
async fn error(r:reqwest::Response,status:u16,code:&str) {assert_eq!(r.status(),status);assert_eq!(r.json::<Value>().await.unwrap()["error"]["code"],code);}
pub(crate) async fn generation(h:&Harness,cookie:&str,id:&str)->Value {
    data(h,cookie,id,"overview",json!({"minutes_west":-60})).await["generation"].clone()
}
pub(crate) async fn start(h:&Harness,cookie:&str,id:&str)->Value {
    let overview=data(h,cookie,id,"overview",json!({"minutes_west":-60})).await;
    assert!(overview["server_now"].is_i64());
    assert_eq!(data(h,cookie,id,"prepare",json!({"generation":overview["generation"]})).await,Value::Null);
    data(h,cookie,id,"start",json!({"generation":overview["generation"],"scope":{"deck_id":"1"},"minutes_west":-60})).await
}
pub(crate) fn answer(started:&Value,id:&str)->Value {
    let card=&started["head"]["cards"][0];
    json!({"session_id":started["session_id"],"minutes_west":-60,"answer_id":id,"card_id":card["card_id"],"state_token":card["state_token"],"render_key":card["render_key"],"rating":"good","answered_at":started["head"]["server_now"],"taken_milliseconds":3000})
}
#[tokio::test]
async fn strict_browser_admission_shapes_and_offsets() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    assert_eq!(h.get("/api/me",Some(&cookie)).await.json::<Value>().await.unwrap()["data"]["study"],true);
    for name in ["overview","prepare","start","resume","refresh","answer","action","undo","redo","deck-action","custom","card-info","settings","end","media"] {
        error(h.post(&format!("/api/me/study/{name}"),json!({}),None).await,401,"authentication_failed").await;
        error(h.post(&format!("/api/me/study/{name}"),json!({}),Some(&cookie)).await,400,"invalid_request").await;
    }
    let member=h.member(&cookie,"study.member").await;let other=member["id"].as_str().unwrap();
    error(request(&h,&cookie,other,"overview",json!({"minutes_west":0})).await,409,"stale_authority").await;
    for body in [json!({"minutes_west":1440}),json!({"minutes_west":-1440}),json!({"minutes_west":1.5}),json!({"minutes_west":0,"extra":true})] {error(request(&h,&cookie,id,"overview",body).await,400,"invalid_request").await;}
    for bytes in [r#"{"minutes_west":0,"minutes_west":60}"#,r#"{"generation":"generated","scope":{"all":true,"deck_id":"1"},"minutes_west":0}"#] {
        let name=if bytes.contains("scope") {"start"}else{"overview"};
        let r=h.client.post(format!("{}/api/me/study/{name}",h.base)).header("origin",ORIGIN).header("cookie",&cookie).header("X-Meguri-Expected-Account",id).header("content-type","application/json").body(bytes).send().await.unwrap();error(r,400,"invalid_request").await;
    }
    for (name,body) in [
        ("start",json!({"scope":{"deck_id":"1"},"minutes_west":-60})),
        ("deck-action",json!({"action_id":"generated-missing-generation","action":{"kind":"unbury","deck_id":"1"},"minutes_west":-60})),
        ("custom",json!({"action_id":"generated-missing-generation","deck_id":"1","custom":{"kind":"practice"},"minutes_west":-60})),
    ] {error(request(&h,&cookie,id,name,body).await,400,"invalid_request").await;}
    let r=h.client.post(format!("{}/api/me/study/overview",h.base)).header("origin","https://other.invalid").header("cookie",&cookie).header("X-Meguri-Expected-Account",id).json(&json!({"minutes_west":0})).send().await.unwrap();error(r,403,"origin_rejected").await;
    error(request(&h,&cookie,id,"settings",json!({"changes":{"rollover_hour":null}})).await,400,"invalid_request").await;
    h.stop().await;
}

#[tokio::test]
async fn full_upload_fences_overview_work_and_receipts_even_when_deck_ids_are_reused() {
    let mut h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap().to_owned();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,&id);
    let old=generation(&h,&cookie,&id).await;
    assert_eq!(data(&h,&cookie,&id,"prepare",json!({"generation":old})).await,Value::Null);
    let start_request=json!({"generation":old,"scope":{"deck_id":"1"},"minutes_west":-60});
    let deck_request=json!({"generation":old,"action_id":"generated-before-upload-unbury","action":{"kind":"unbury","deck_id":"1"},"minutes_west":-60});
    let custom_request=json!({"generation":old,"action_id":"generated-before-upload-practice","deck_id":"1","custom":{"kind":"practice"},"minutes_west":-60});
    data(&h,&cookie,&id,"start",start_request.clone()).await;
    assert_eq!(data(&h,&cookie,&id,"deck-action",deck_request.clone()).await,Value::Null);
    assert_eq!(data(&h,&cookie,&id,"custom",custom_request.clone()).await["result"],"started");
    let mut fresh_deck=deck_request.clone();fresh_deck["action_id"]=json!("generated-after-upload-unbury");
    let mut fresh_custom=custom_request.clone();fresh_custom["action_id"]=json!("generated-after-upload-practice");
    let stale=[
        ("start",start_request.clone()),
        ("start",json!({"generation":old,"scope":{"all":true},"minutes_west":-60})),
        ("deck-action",deck_request),("custom",custom_request),
        ("deck-action",fresh_deck.clone()),("custom",fresh_custom.clone()),
    ];
    // Transfer the same prepared collection, retaining its deck/card identities.
    let collection=path(&h,&id);let c=schema::open(&collection,true).unwrap();
    c.execute("UPDATE cards SET queue=-2",[]).unwrap();schema::checkpoint(&c).unwrap();drop(c);
    let bytes=std::fs::read(collection).unwrap();
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let upload=h.client.post(format!("{}/sync/upload",h.base)).header("anki-sync",json!({"v":11,"k":key,"c":"synthetic","s":"generated-study-replace"}).to_string()).body(zstd::stream::encode_all(bytes.as_slice(),0).unwrap()).send().await.unwrap();
    assert_eq!(upload.status(),200);assert_eq!(zstd::stream::decode_all(upload.bytes().await.unwrap().as_ref()).unwrap(),b"OK");
    let current=generation(&h,&cookie,&id).await;assert_ne!(current,old);
    let c=schema::open(&path(&h,&id),false).unwrap();
    let before:(i64,i64)=c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();drop(c);
    // Restart also removes old volatile sessions and reconciles external receipts.
    for restart in [false,true] {
        if restart {h=Harness::reopen(h.stop().await).await;}
        for (name,body) in &stale {error(request(&h,&cookie,&id,name,body.clone()).await,409,"generation_changed").await;}
        let c=schema::open(&path(&h,&id),false).unwrap();
        assert_eq!(c.query_row("SELECT count(*) FROM decks WHERE id=1",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE did=1 AND queue=-2",[],|r|r.get::<_,i64>(0)).unwrap(),2);
        assert_eq!(c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),before);
        drop(c);
        if restart {assert_eq!(data(&h,&cookie,&id,"resume",json!({"session_id":null,"generation":null,"recovery":null,"minutes_west":-60})).await,json!({"result":"expired"}));}
    }
    let mut valid_deck=fresh_deck.clone();valid_deck["generation"]=current.clone();
    assert_eq!(data(&h,&cookie,&id,"deck-action",valid_deck.clone()).await,Value::Null);
    assert_eq!(data(&h,&cookie,&id,"deck-action",valid_deck).await,Value::Null);
    error(request(&h,&cookie,&id,"deck-action",fresh_deck).await,409,"generation_changed").await;
    let mut valid_start=start_request;valid_start["generation"]=current.clone();
    assert_eq!(data(&h,&cookie,&id,"start",valid_start).await["generation"],current);
    let mut valid_custom=fresh_custom.clone();valid_custom["generation"]=current;
    let practice=data(&h,&cookie,&id,"custom",valid_custom.clone()).await;assert_eq!(practice["result"],"started");
    assert_eq!(data(&h,&cookie,&id,"custom",valid_custom).await["started"]["session_id"],practice["started"]["session_id"]);
    error(request(&h,&cookie,&id,"custom",fresh_custom).await,409,"generation_changed").await;
    h.stop().await;
}
#[tokio::test]
async fn duplicate_answers_restart_replay_and_content_binding() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap().to_owned();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,&id);
    let started=start(&h,&cookie,&id).await;assert_eq!(started["head"]["cards"].as_array().unwrap().len(),2);
    let body=answer(&started,"generated-answer");
    let (a,b)=tokio::join!(request(&h,&cookie,&id,"answer",body.clone()),request(&h,&cookie,&id,"answer",body.clone()));
    let mut outcomes=Vec::new();
    for r in [a,b] {
        assert_eq!(r.status(),200);let mut outcome=r.json::<Value>().await.unwrap()["data"].clone();assert_eq!(outcome["result"],"accepted");
        // W14.4 refreshes the live head separately from the durable outcome.
        outcome.as_object_mut().unwrap().remove("head");outcomes.push(outcome);
    }
    assert_eq!(outcomes[0],outcomes[1]);
    let c=schema::open(&path(&h,&id),false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);drop(c);
    // Receipt is outside the collection and remains valid after service-key rotation.
    let h=Harness::reopen(h.stop().await).await;
    let mut replay=data(&h,&cookie,&id,"answer",body.clone()).await;assert_eq!(replay["result"],"accepted");assert!(replay["head"].is_null());
    replay.as_object_mut().unwrap().remove("head");assert_eq!(replay,outcomes[0]);
    let mut changed=body;changed["rating"]=json!("easy");error(request(&h,&cookie,&id,"answer",changed).await,400,"invalid_request").await;
    let c=schema::open(&path(&h,&id),false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(c.query_row("SELECT count(*) FROM sqlite_schema WHERE name LIKE 'study_%'",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(c);h.stop().await;
}
#[tokio::test]
async fn unchanged_rendered_note_deletes_through_study_and_can_be_undone() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;
    let card=started["head"]["cards"][0].clone();
    let deleted=data(&h,&cookie,id,"action",json!({"session_id":started["session_id"],"action_id":"generated-delete",
        "action":{"kind":"delete_note","note_id":card["note_id"],"note_revision":card["note_revision"],"note_card_count":card["note_card_count"]}})).await;
    let c=schema::open(&path(&h,id),false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE id=?1",[card["note_id"].as_str().unwrap()],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT count(*) FROM cards WHERE nid=?1",[card["note_id"].as_str().unwrap()],|r|r.get::<_,i64>(0)).unwrap(),0);
    drop(c);
    let undone=data(&h,&cookie,id,"undo",json!({"session_id":started["session_id"],"step_id":deleted["head"]["undo"]["step_id"]})).await;
    assert_eq!(undone["head"]["cards"][0]["card_id"],card["card_id"]);
    assert_eq!(undone["head"]["cards"][0]["note_id"],card["note_id"]);
    assert_eq!(undone["head"]["cards"][0]["note_card_count"],card["note_card_count"]);
    assert_ne!(undone["head"]["cards"][0]["note_revision"],card["note_revision"],"undo publishes fresh note stamps");
    h.stop().await;
}
#[tokio::test]
async fn actions_undo_redo_and_history_delivery_fence() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;
    let action=json!({"session_id":started["session_id"],"action_id":"generated-flag","action":{"kind":"flag","card_id":started["head"]["cards"][0]["card_id"],"flag":3}});
    let flagged=data(&h,&cookie,id,"action",action.clone()).await;assert_eq!(flagged["head"]["cards"][0]["flag"],3);
    data(&h,&cookie,id,"action",action).await;
    let undone=data(&h,&cookie,id,"undo",json!({"session_id":started["session_id"],"step_id":flagged["head"]["undo"]["step_id"]})).await;assert_eq!(undone["head"]["cards"][0]["flag"],0);
    let redone=data(&h,&cookie,id,"redo",json!({"session_id":started["session_id"],"step_id":undone["head"]["redo"]["step_id"]})).await;assert_eq!(redone["head"]["cards"][0]["flag"],3);
    let grade=answer(&json!({"session_id":started["session_id"],"head":redone["head"]}),"generated-graded");
    let graded=data(&h,&cookie,id,"answer",grade).await;assert_eq!(graded["result"],"accepted");let step=graded["head"]["undo"]["step_id"].clone();
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    for (name,body) in [("start",json!({"minUsn":0,"lnewer":false,"graves":null})),("applyChanges",json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})),("chunk",json!({})),("abort",json!({}))] {
        let r=h.client.post(format!("{}/sync/{name}",h.base)).header("anki-sync",json!({"v":11,"k":key,"s":"generated-study-peer","c":"synthetic"}).to_string()).body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap()).send().await.unwrap();assert_eq!(r.status(),200);r.bytes().await.unwrap();
    }
    error(request(&h,&cookie,id,"undo",json!({"session_id":started["session_id"],"step_id":step})).await,409,"undo_unavailable").await;
    let refreshed=data(&h,&cookie,id,"refresh",json!({"session_id":started["session_id"],"minutes_west":-60,"shown_card_id":null})).await;assert!(refreshed["head"]["undo"].is_null());h.stop().await;
}
#[tokio::test]
async fn deleted_reused_note_undo_redo_clears_graves_and_reaches_incremental_sync() {
    async fn native(h:&Harness,key:&str,name:&str,body:Value)->Value {
        let r=h.client.post(format!("{}/sync/{name}",h.base))
            .header("anki-sync",json!({"v":11,"k":key,"s":"generated-study-restore","c":"synthetic"}).to_string())
            .body(zstd::stream::encode_all(serde_json::to_vec(&body).unwrap().as_slice(),0).unwrap()).send().await.unwrap();
        assert_eq!(r.status(),200,"{name}");
        serde_json::from_slice(&zstd::stream::decode_all(r.bytes().await.unwrap().as_ref()).unwrap()).unwrap()
    }
    async fn round(h:&Harness,key:&str,min:Value,total:u32)->(Value,Value,Value) {
        let meta=native(h,key,"meta",json!({"v":11,"cv":"synthetic"})).await;
        let graves=native(h,key,"start",json!({"minUsn":min,"lnewer":false,"graves":null})).await;
        native(h,key,"applyChanges",json!({"changes":{"models":[],"decks":[[],[]],"tags":[]}})).await;
        let chunk=native(h,key,"chunk",json!({})).await;
        assert_eq!(chunk["done"],true);assert_eq!(chunk["revlog"],json!([]));
        assert_eq!(native(h,key,"applyChunk",json!({"chunk":{"done":true}})).await,Value::Null);
        let counts=json!([[0,0,0],total,total,0,0,1,1,1]);
        assert_eq!(native(h,key,"sanityCheck2",json!({"client":counts})).await,json!({"status":"ok","c":counts,"s":counts}));
        assert!(native(h,key,"finish",json!({})).await.as_i64().unwrap()>0);
        (meta,graves,chunk)
    }
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;let shown=&started["head"]["cards"][0];
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let (_,graves,chunk)=round(&h,&key,json!(0),2).await;
    assert_eq!(graves,json!({"cards":[],"notes":[],"decks":[]}));assert_eq!(chunk["notes"].as_array().unwrap().len(),2);
    let min=native(&h,&key,"meta",json!({"v":11,"cv":"synthetic"})).await["usn"].clone();
    assert!(min.as_i64().unwrap()>0);
    let nid=shown["note_id"].as_str().unwrap().parse::<i64>().unwrap();let cid=shown["card_id"].as_str().unwrap().parse::<i64>().unwrap();
    let c=schema::open(&path(&h,id),true).unwrap();
    let fields:String=c.query_row("SELECT flds FROM notes WHERE id=?1",[nid],|r|r.get(0)).unwrap();
    // Both identities were deleted in an earlier generation and then reused.
    c.execute("INSERT INTO graves VALUES(?1,1,0)",[nid]).unwrap();
    c.execute("INSERT INTO graves VALUES(?1,0,0)",[cid]).unwrap();
    let deleted=data(&h,&cookie,id,"action",json!({"session_id":started["session_id"],"action_id":"generated-delete-reused","action":{"kind":"delete_note","note_id":shown["note_id"],"note_revision":shown["note_revision"],"note_card_count":shown["note_card_count"]}})).await;
    let undone=data(&h,&cookie,id,"undo",json!({"session_id":started["session_id"],"step_id":deleted["head"]["undo"]["step_id"]})).await;
    assert_eq!(c.query_row("SELECT count(*) FROM graves WHERE (oid=?1 AND type=1) OR (oid=?2 AND type=0)",params![nid,cid],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT flds FROM notes WHERE id=?1",[nid],|r|r.get::<_,String>(0)).unwrap(),fields);
    let redone=data(&h,&cookie,id,"redo",json!({"session_id":started["session_id"],"step_id":undone["head"]["redo"]["step_id"]})).await;
    assert_eq!(c.query_row("SELECT count(*) FROM notes WHERE id=?1",[nid],|r|r.get::<_,i64>(0)).unwrap(),0);
    let (meta,graves,chunk)=round(&h,&key,min,1).await;
    assert_eq!(graves,json!({"cards":[cid],"notes":[nid],"decks":[]}));
    assert_eq!(chunk["notes"],json!([]));assert_eq!(chunk["cards"],json!([]));
    // Redo must have captured the removed note grave as well as the card grave.
    // A later undo publishes the restored rows without publishing deletions.
    let restored=data(&h,&cookie,id,"undo",json!({"session_id":started["session_id"],"step_id":redone["head"]["undo"]["step_id"]})).await;
    assert_eq!(restored["head"]["cards"][0]["note_id"],shown["note_id"]);
    let (_,graves,chunk)=round(&h,&key,meta["usn"].clone(),2).await;
    assert_eq!(graves,json!({"cards":[],"notes":[],"decks":[]}));
    assert_eq!(chunk["notes"].as_array().unwrap().len(),1);assert_eq!(chunk["notes"][0][0],nid);assert_eq!(chunk["notes"][0][6],fields);
    assert_eq!(chunk["cards"].as_array().unwrap().len(),1);assert_eq!(chunk["cards"][0][0],cid);
    assert_eq!(chunk["notes"][0][4],chunk["cards"][0][5]);
    assert!(chunk["notes"][0][4].as_i64().unwrap()>=meta["usn"].as_i64().unwrap());
    drop(c);h.stop().await;
}
#[tokio::test]
async fn same_account_reauthentication_and_render_conflict() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;let body=answer(&started,"generated-recovered");
    let metadata=rusqlite::Connection::open(h.database()).unwrap();metadata.execute("UPDATE credentials SET expires_at=0 WHERE account_id=?1 AND kind='session'",[id]).unwrap();drop(metadata);
    let cookie=h.login("root.admin",PASSWORD).await;
    let recovered=data(&h,&cookie,id,"answer",body).await;assert_eq!(recovered["result"],"accepted");assert_ne!(recovered["session_id"],started["session_id"]);
    let started=data(&h,&cookie,id,"start",json!({"generation":generation(&h,&cookie,id).await,"scope":{"all":true},"minutes_west":-60})).await;
    let body=answer(&started,"generated-stale-render");let c=schema::open(&path(&h,id),true).unwrap();
    c.execute("UPDATE notes SET flds='Changed prompt\u{1f}Changed response',mod=mod+1 WHERE id=?1",[started["head"]["cards"][0]["note_id"].as_str().unwrap()]).unwrap();
    let n=c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap();
    assert_eq!(data(&h,&cookie,id,"answer",body).await["result"],"changed");assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),n);drop(c);h.stop().await;
}
#[tokio::test]
async fn media_is_head_allowlisted_private_and_account_bound() {
    use sha2::{Digest,Sha256};use sha1::Sha1;
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let bytes=b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\" height=\"1\"/></svg>";
    let blob=format!("blob-{}",meguri_sync_server::crypto::random_token().unwrap());let file=h.path().join("state/accounts").join(id).join("media").join(&blob);
    std::fs::write(&file,bytes).unwrap();std::fs::set_permissions(&file,std::fs::Permissions::from_mode(0o600)).unwrap();
    let c=rusqlite::Connection::open(h.database()).unwrap();
    c.execute("INSERT INTO media_blobs(account_id,blob,size,sha1,sha256) VALUES(?1,?2,?3,?4,?5)",params![id,blob,bytes.len() as i64,Sha1::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect::<String>(),Sha256::digest(bytes).to_vec()]).unwrap();
    c.execute("INSERT INTO media_names(account_id,name,usn,blob) VALUES(?1,'diagram.svg',1,?2)",params![id,blob]).unwrap();c.execute("UPDATE accounts SET media_usn=1 WHERE id=?1",[id]).unwrap();drop(c);
    let started=start(&h,&cookie,id).await;
    let r=request(&h,&cookie,id,"media",json!({"session_id":started["session_id"],"name":"diagram.svg"})).await;
    assert_eq!(r.status(),200);assert_eq!(r.headers()["content-type"],"image/svg+xml");assert_eq!(r.headers()["cache-control"],"private, no-store");assert_eq!(r.headers()["x-content-type-options"],"nosniff");assert_eq!(r.bytes().await.unwrap().as_ref(),bytes);
    error(request(&h,&cookie,id,"media",json!({"session_id":started["session_id"],"name":"../collection.anki2"})).await,404,"not_found").await;
    data(&h,&cookie,id,"end",json!({"session_id":started["session_id"]})).await;
    error(request(&h,&cookie,id,"media",json!({"session_id":started["session_id"],"name":"diagram.svg"})).await,409,"session_gone").await;h.stop().await;
}
#[tokio::test]
async fn practice_is_ephemeral_custom_is_idempotent_and_settings_return_synced_values() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;
    let settings=data(&h,&cookie,id,"settings",json!({"changes":{}})).await;
    for field in ["show_play_buttons","interrupt_audio"] {assert!(settings[field].is_boolean());}
    for field in ["learn_ahead_minutes","rollover_hour"] {assert!(settings[field].is_u64());}
    let settings=data(&h,&cookie,id,"settings",json!({"changes":{"show_play_buttons":false},"minutes_west":-60,"generation":started["generation"]})).await;assert_eq!(settings["show_play_buttons"],false);assert!(settings["interrupt_audio"].is_boolean());
    let custom=json!({"generation":generation(&h,&cookie,id).await,"action_id":"generated-practice","deck_id":"1","custom":{"kind":"practice"},"minutes_west":-60});
    let practice=data(&h,&cookie,id,"custom",custom.clone()).await;assert_eq!(practice["result"],"started");assert_eq!(practice["started"]["head"]["cards"][0]["practice"],true);
    let duplicate=data(&h,&cookie,id,"custom",custom).await;assert_eq!(duplicate["started"]["session_id"],practice["started"]["session_id"]);
    error(request(&h,&cookie,id,"refresh",json!({"session_id":started["session_id"],"minutes_west":-60,"shown_card_id":null})).await,409,"session_gone").await;
    let c=schema::open(&path(&h,id),false).unwrap();let before:(i64,i64)=c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    let graded=data(&h,&cookie,id,"answer",answer(&practice["started"],"generated-practice-grade")).await;assert_eq!(graded["result"],"accepted");
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),before);
    let undone=data(&h,&cookie,id,"undo",json!({"session_id":practice["started"]["session_id"],"step_id":graded["head"]["undo"]["step_id"]})).await;assert_eq!(undone["head"]["cards"][0]["card_id"],practice["started"]["head"]["cards"][0]["card_id"]);
    let resume=json!({"session_id":practice["started"]["session_id"],"generation":practice["started"]["generation"],"recovery":practice["started"]["recovery"],"minutes_west":-60});
    let totals=data(&h,&cookie,id,"resume",resume.clone()).await;
    assert_eq!(totals["result"],"resumed");assert_eq!(totals["started"]["session_id"],practice["started"]["session_id"]);
    assert_eq!(totals["started"]["studied"]["answers"],0);assert_eq!(totals["started"]["head"]["cards"][0]["practice"],true);
    let redone=data(&h,&cookie,id,"redo",json!({"session_id":practice["started"]["session_id"],"step_id":undone["head"]["redo"]["step_id"]})).await;
    assert_eq!(redone["head"]["cards"][0]["practice"],true);
    let totals=data(&h,&cookie,id,"resume",resume).await;
    assert_eq!(totals["started"]["studied"]["answers"],1);assert_eq!(totals["started"]["studied"]["cards"],1);
    assert_eq!(totals["started"]["studied"]["milliseconds"],3000);
    assert_eq!(data(&h,&cookie,id,"answer",answer(&totals["started"],"generated-practice-after-redo")).await["result"],"accepted");
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);
    assert_eq!(c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),before);
    assert_eq!(data(&h,&cookie,id,"deck-action",json!({"generation":generation(&h,&cookie,id).await,"action_id":"generated-empty-unbury","action":{"kind":"unbury","deck_id":"1"},"minutes_west":-60})).await,Value::Null);drop(c);h.stop().await;
}

#[tokio::test]
async fn resume_discovers_current_session_and_never_displaces_a_newer_scope_or_sign_in() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let old=start(&h,&cookie,id).await;
    let recovery=json!({"session_id":old["session_id"],"generation":old["generation"],"recovery":old["recovery"],"minutes_west":-60});
    let discovered=data(&h,&cookie,id,"resume",json!({"session_id":null,"generation":null,"recovery":null,"minutes_west":-60})).await;
    assert_eq!(discovered["started"]["session_id"],old["session_id"]);
    let newer=data(&h,&cookie,id,"start",json!({"generation":generation(&h,&cookie,id).await,"scope":{"all":true},"minutes_west":-60})).await;
    assert_ne!(newer["session_id"],old["session_id"]);
    assert_eq!(data(&h,&cookie,id,"resume",recovery.clone()).await,json!({"result":"displaced"}));
    let other_cookie=h.login("root.admin",PASSWORD).await;
    assert_eq!(data(&h,&other_cookie,id,"resume",json!({"session_id":null,"generation":null,"recovery":null,"minutes_west":-60})).await,json!({"result":"displaced"}));
    // The newer offer and totals still belong to its original client.
    let current=data(&h,&cookie,id,"resume",json!({"session_id":newer["session_id"],"generation":newer["generation"],"recovery":null,"minutes_west":-60})).await;
    assert_eq!(current["started"]["session_id"],newer["session_id"]);assert_eq!(current["started"]["studied"],newer["studied"]);
    assert_eq!(current["started"]["head"]["cards"][0]["card_id"],newer["head"]["cards"][0]["card_id"]);
    data(&h,&cookie,id,"end",json!({"session_id":newer["session_id"]})).await;
    assert_eq!(data(&h,&cookie,id,"resume",json!({"session_id":old["session_id"],"generation":old["generation"],"recovery":null,"minutes_west":-60})).await,json!({"result":"expired"}));
    let rebuilt=data(&h,&cookie,id,"resume",recovery).await;
    assert_eq!(rebuilt["result"],"resumed");assert_eq!(rebuilt["started"]["resumed"],false);assert_ne!(rebuilt["started"]["session_id"],old["session_id"]);
    h.stop().await;
}

#[tokio::test]
async fn custom_receipt_after_restart_recovers_practice_without_replaying_or_replacing() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap().to_owned();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,&id);
    start(&h,&cookie,&id).await;
    let custom=json!({"generation":generation(&h,&cookie,&id).await,"action_id":"generated-lost-custom-reply","deck_id":"1","custom":{"kind":"practice"},"minutes_west":-60});
    let original=data(&h,&cookie,&id,"custom",custom.clone()).await;
    assert_eq!(original["started"]["recovery"],json!({"practice_deck_id":"1"}));
    let h=Harness::reopen(h.stop().await).await;
    let receipt=data(&h,&cookie,&id,"custom",custom).await;
    assert_eq!(receipt["result"],"started");assert!(receipt["started"]["head"].is_null());
    assert_eq!(receipt["started"]["session_id"],original["started"]["session_id"]);
    let resume=json!({"session_id":receipt["started"]["session_id"],"generation":receipt["started"]["generation"],"recovery":receipt["started"]["recovery"],"minutes_west":-60});
    let recovered=data(&h,&cookie,&id,"resume",resume.clone()).await;
    assert_eq!(recovered["result"],"resumed");assert_eq!(recovered["started"]["head"]["cards"][0]["practice"],true);
    assert_eq!(data(&h,&cookie,&id,"answer",answer(&recovered["started"],"generated-recovered-practice-answer")).await["result"],"accepted");
    let newer=data(&h,&cookie,&id,"start",json!({"generation":generation(&h,&cookie,&id).await,"scope":{"all":true},"minutes_west":-60})).await;
    assert_eq!(data(&h,&cookie,&id,"resume",resume).await,json!({"result":"displaced"}));
    let current=data(&h,&cookie,&id,"resume",json!({"session_id":newer["session_id"],"generation":newer["generation"],"recovery":null,"minutes_west":-60})).await;
    assert_eq!(current["started"]["session_id"],newer["session_id"]);
    let c=schema::open(&path(&h,&id),false).unwrap();assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),0);drop(c);
    h.stop().await;
}

#[tokio::test]
async fn pending_answer_refresh_keeps_the_original_offer_before_retry() {
    let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
    let started=start(&h,&cookie,id).await;
    let body=answer(&started,"generated-pending-visibility-retry");
    let refreshed=data(&h,&cookie,id,"refresh",json!({"session_id":started["session_id"],"minutes_west":-60,"shown_card_id":body["card_id"]})).await;
    assert_eq!(refreshed["head"]["cards"][0]["card_id"],body["card_id"]);
    assert_eq!(refreshed["head"]["cards"][0]["state_token"],body["state_token"]);
    assert_eq!(refreshed["head"]["cards"][0]["render_key"],body["render_key"]);
    assert!(refreshed["last_answer_id"].is_null());
    assert_eq!(data(&h,&cookie,id,"answer",body.clone()).await["result"],"accepted");
    // A later refresh cannot turn a committed pending receipt into a regrade.
    let refreshed=data(&h,&cookie,id,"refresh",json!({"session_id":started["session_id"],"minutes_west":-60,"shown_card_id":body["card_id"]})).await;
    assert_eq!(refreshed["last_answer_id"],body["answer_id"]);
    assert_eq!(data(&h,&cookie,id,"answer",body).await["result"],"accepted");
    let c=schema::open(&path(&h,id),false).unwrap();
    assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    drop(c);h.stop().await;
}

#[tokio::test]
async fn committed_receipts_survive_a_vanished_deck_and_retire_only_the_live_slot() {
    for practice in [false,true] {
        let h=Harness::new().await;let account=h.setup().await;let id=account["id"].as_str().unwrap();let cookie=h.login("root.admin",PASSWORD).await;seed(&h,id);
        let started=start(&h,&cookie,id).await;
        let (name,body)=if practice {
            ("custom",json!({"generation":generation(&h,&cookie,id).await,"action_id":"generated-vanished-practice","deck_id":"1","custom":{"kind":"practice"},"minutes_west":-60}))
        } else {
            ("answer",answer(&started,"generated-vanished-deck-answer"))
        };
        let mut committed=data(&h,&cookie,id,name,body.clone()).await;
        let live=if practice {committed["started"].clone()} else {started};
        let c=schema::open(&path(&h,id),true).unwrap();
        c.execute("DELETE FROM decks WHERE id=1",[]).unwrap();
        let stamps:(i64,i64)=c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        let mut changed=body.clone();
        if practice {changed["custom"]=json!({"kind":"more_new","count":1});} else {changed["rating"]=json!("easy");}
        error(request(&h,&cookie,id,name,changed).await,400,"invalid_request").await;
        committed["head"]=Value::Null;
        if practice {committed["started"]["head"]=Value::Null;}
        assert_eq!(data(&h,&cookie,id,name,body.clone()).await,committed);
        let resume=json!({"session_id":live["session_id"],"generation":live["generation"],"recovery":null,"minutes_west":-60});
        assert_eq!(data(&h,&cookie,id,"resume",resume).await,json!({"result":"expired"}));
        error(request(&h,&cookie,id,"resume",json!({"session_id":live["session_id"],"generation":live["generation"],"recovery":live["recovery"],"minutes_west":-60})).await,404,"not_found").await;
        assert_eq!(data(&h,&cookie,id,name,body).await,committed);
        assert_eq!(c.query_row("SELECT count(*) FROM revlog",[],|r|r.get::<_,i64>(0)).unwrap(),if practice {0} else {1});
        assert_eq!(c.query_row("SELECT usn,mod FROM col",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).unwrap(),stamps);
        drop(c);h.stop().await;
    }
}
