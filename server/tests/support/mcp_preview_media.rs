// SPDX-License-Identifier: MIT
//! Synthetic native transport coverage; OAuth callbacks are inspected only.
use super::*;
use base64::engine::general_purpose::STANDARD;
use std::io::Write;
#[path = "../../src/mcp_transport/mcp_read_fixture.rs"]
#[allow(dead_code)]
mod generated;

pub(super) async fn media_grant(h: &Harness, c: &Client, cookie: &str, write: bool) -> Value {
    let verifier = crypto::random_token().unwrap();
    let p = authorization(&verifier,write);
    let response = c.get(format!("{}/oauth/authorize?{}",h.base,encoded(&p))).send().await.unwrap();
    assert_eq!(response.status(),302);
    let handle = response.headers()["location"].to_str().unwrap().split_once("#request=").unwrap().1.to_owned();
    let view = h.post("/api/mcp/authorization/read",json!({"request":handle}),Some(cookie)).await;
    assert_eq!(view.status(),200,"media consent read");
    let view: Value = view.json().await.unwrap();
    assert_eq!(view["data"]["permission_version"],2);
    assert_eq!(view["data"]["access_options"],if write {json!(["read","read_write"])} else {json!(["read"])});
    for flag in ["allow_review","allow_media","allow_backups"] { assert!(view["data"].get(flag).is_none()); }
    let approval = json!({"request":handle,"decision":if write {"read_write"} else {"read"},"permission_version":2});
    let decision = h.post("/api/mcp/authorization/decide",approval,Some(cookie)).await;
    assert_eq!(decision.status(),200,"media consent decision");
    let decision: Value = decision.json().await.unwrap();
    let callback = url::Url::parse(decision["data"]["redirect_to"].as_str().unwrap()).unwrap();
    let params: BTreeMap<_,_> = callback.query_pairs().into_owned().collect();
    assert_eq!(params["state"],p["state"]);
    let response = token(h,c,&params["code"],&verifier).await;
    assert_eq!(response.status(),200);
    let tokens: Value = response.json().await.unwrap();
    assert_eq!(tokens["scope"],if write {"collection:read collection:write"} else {"collection:read"});
    tokens
}
fn collection(h: &Harness, id: &str) -> std::path::PathBuf {
    let account = h.path().join("state/accounts").join(id);
    let pointer = std::fs::read_to_string(account.join("current-collection")).unwrap();
    let generation = pointer.lines().find_map(|line|line.strip_prefix("generation=")).unwrap();
    let path = account.join("generations").join(generation).join("collection.anki2");
    let db = meguri_sync_server::collection::schema::open(&path,true).unwrap();
    generated::populate(&db);
    path
}
fn set_front(path: &std::path::Path, front: &str) {
    let db = meguri_sync_server::collection::schema::open(path,true).unwrap();
    db.execute("UPDATE notes SET flds=?1 WHERE id=9007199254740993",[format!("{front}\u{1f}answer")]).unwrap();
}
async fn upload(h: &Harness, c: &Client, username: &str, items: &[(&str,Vec<u8>)]) {
    let key = native_exchange(h,c,"hostKey","",json!({"u":username,"p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut names = Vec::new();
    for (index,(name,bytes)) in items.iter().enumerate() {
        let entry = index.to_string();
        zip.start_file(&entry,options).unwrap(); zip.write_all(bytes).unwrap();
        names.push(json!([name,entry]));
    }
    zip.start_file("_meta",options).unwrap();
    zip.write_all(&serde_json::to_vec(&names).unwrap()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let response = c.post(format!("{}/msync/uploadChanges",h.base))
        .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-preview","s":""}).to_string())
        .body(zstd::stream::encode_all(bytes.as_slice(),0).unwrap()).send().await.unwrap();
    assert_eq!(response.status(),200);
    let value: Value = serde_json::from_slice(&zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap()).unwrap();
    assert_eq!(value["err"],"");
    assert_eq!(value["data"][0],items.len());
}
fn request(h: &Harness, c: &Client, access: &str, revision: &str, name: &str, arguments: Value) -> reqwest::RequestBuilder {
    let mut params = json!({"name":name,"arguments":arguments});
    let mut request = c.post(format!("{}/mcp",h.base)).bearer_auth(access).header("mcp-protocol-version",revision);
    if revision == "2026-07-28" {
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":revision,
            "io.modelcontextprotocol/clientInfo":{"name":"Generated preview","version":"1"},
            "io.modelcontextprotocol/clientCapabilities":{}});
        request = request.header("mcp-method","tools/call").header("mcp-name",name);
    }
    request.json(&json!({"jsonrpc":"2.0","id":"generated-media","method":"tools/call","params":params}))
}
async fn result(response: reqwest::Response) -> Value {
    assert_eq!(response.status(),200);
    let bytes = response.bytes().await.unwrap();
    assert!(bytes.len() <= meguri_sync_server::mcp_transport::MAX_RESPONSE_BYTES);
    let envelope: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(envelope["jsonrpc"],"2.0"); assert_eq!(envelope["id"],"generated-media");
    let result = envelope["result"].clone();
    assert_eq!(result["isError"],false);
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text,result["structuredContent"]);
    assert!(text.get("previewMedia").is_none()); assert!(text.get("_meta").is_none());
    assert_eq!(result["_meta"]["ui"]["resourceUri"],"ui://meguri/card-preview-v1.html");
    result
}

const FRONT: &str = r#"[sound:voice.wav]<img src="pixel.bin"><audio src='voice.wav'></audio><img src="missing.gif"><img src="https://example.test/remote.gif"><img src="../private">"#;
fn preview_tools() -> [(&'static str,Value);2] {
    [("get_cards",json!({"card_ids":[generated::BIG_ID]})),
        ("validate_notes",json!({"notes":[{"deck_id":"1","note_type_id":"10","fields":{"Front":FRONT}}]}))]
}
fn assert_full_media(got: &Value, gif: &[u8], wav: &[u8]) {
    let media = got["_meta"]["previewMedia"].as_object().unwrap(); assert_eq!(media.len(),2);
    for (name,mime,bytes) in [("pixel.bin","image/gif",gif),("voice.wav","audio/wav",wav)] {
        assert_eq!(media[name].as_object().unwrap().len(),2);
        assert_eq!(media[name]["mime"],mime);
        assert_eq!(STANDARD.decode(media[name]["data"].as_str().unwrap()).unwrap(),bytes);
        assert_eq!(media[name]["data"],STANDARD.encode(bytes));
        assert!(!got["content"][0]["text"].as_str().unwrap().contains(media[name]["data"].as_str().unwrap()));
    }
}

async fn assert_permission_denied(h: &Harness, c: &Client, access: &str, revision: &str, writes: bool, reconnect: bool) {
    let mut calls = vec![
        ("manage_empty_cards",json!({"note_ids":[generated::BIG_ID]})),
        ("set_card_flags",json!({"card_ids":[generated::BIG_ID],"flag":1})),
        ("preview_changes",json!({"action":"set_card_flags","arguments":{"card_ids":[generated::BIG_ID],"flag":1}})),
        ("apply_changes",json!({"plan_id":crypto::random_token().unwrap(),"request_id":"generated-denied"})),
        ("list_operations",json!({})),
    ];
    if writes {
        calls.push(("create_note",json!({"deck_id":"1","note_type_id":"10","fields":{"Front":"denied","Back":"answer"}})));
        calls.push(("edit_note",json!({"note_id":generated::BIG_ID,"revision":"generated","fields":{"Front":"denied"}})));
        calls.push(("prepare_media_upload",json!({})));
    }
    for (name,args) in calls {
        let response = request(h,c,access,revision,name,args).send().await.unwrap();
        assert_eq!(response.status(),200,"{name}");
        let body: Value = response.json().await.unwrap();
        assert!(body.get("error").is_none(),"valid tool arguments: {body}");
        assert_eq!(body["result"]["isError"],true,"{name}: {body}");
        let challenge = body["result"]["_meta"]["mcp/www_authenticate"][0].as_str().unwrap();
        assert!(challenge.contains("insufficient_scope"),"{name}: {body}");
        assert!(challenge.contains("scope=\"collection:read collection:write\""),"{challenge}");
        let description = if reconnect {"Reconnect Meguri and choose Read + Write"} else {"Additional collection permission required"};
        assert!(challenge.contains(&format!("error_description=\"{description}\"")),"{challenge}");
        assert_eq!(body["result"]["content"][0]["text"],description);
        assert!(body["result"]["_meta"].get("previewMedia").is_none());
    }
}

#[tokio::test]
async fn native_previews_keep_approved_media_out_of_model_content_through_refresh_and_revoke() {
    for write in [false,true] {
        let h = Harness::new().await; let c = local_client(); let identity = h.setup().await;
        let cookie = h.login("root.admin",PASSWORD).await;
        let path = collection(&h,identity["id"].as_str().unwrap());
        set_front(&path,FRONT);
        let gif = attachment_formats::gif(); let wav = attachment_formats::wav();
        upload(&h,&c,"root.admin",&[("pixel.bin",gif.clone()),("voice.wav",wav.clone()),("unreferenced.gif",gif.clone())]).await;
        let tokens = media_grant(&h,&c,&cookie,write).await;
        for revision in ["2026-07-28","2025-11-25"] {
            for (name,args) in preview_tools().into_iter().chain([("get_cards",json!({"latest_count":2}))]) {
                let got = result(request(&h,&c,tokens["access_token"].as_str().unwrap(),revision,name,args).send().await.unwrap()).await;
                assert_full_media(&got,&gif,&wav);
            }
            let ticket = collection_ticket_revision(&h,&c,tokens["access_token"].as_str().unwrap(),revision).await;
            let download = redeem_collection(&h,&c,&ticket).await;
            assert_eq!(download.status(),200);
            assert!(download.bytes().await.unwrap().starts_with(b"SQLite format 3\0"));
            if !write {
                assert_permission_denied(&h,&c,tokens["access_token"].as_str().unwrap(),revision,true,false).await;
            }
        }
        let mut refresh: BTreeMap<String,String> = [("grant_type","refresh_token".into()),("client_id",CLIENT.into()),("refresh_token",tokens["refresh_token"].as_str().unwrap().into()),("resource",format!("{ORIGIN}/mcp"))]
            .into_iter().map(|(k,v)|(k.into(),v)).collect();
        let rotated = c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap();
        assert_eq!(rotated.status(),200,"media token refresh");
        let rotated: Value = rotated.json().await.unwrap();
        assert_eq!(rotated["scope"],tokens["scope"]);
        for revision in ["2026-07-28","2025-11-25"] {
            for (name,args) in preview_tools().into_iter().chain([("get_cards",json!({"latest_count":2}))]) {
                let got = result(request(&h,&c,rotated["access_token"].as_str().unwrap(),revision,name,args).send().await.unwrap()).await;
                assert_full_media(&got,&gif,&wav);
            }
            let ticket = collection_ticket_revision(&h,&c,rotated["access_token"].as_str().unwrap(),revision).await;
            assert_eq!(redeem_collection(&h,&c,&ticket).await.status(),200);
            if !write {
                assert_permission_denied(&h,&c,rotated["access_token"].as_str().unwrap(),revision,true,false).await;
            }
        }
        let grants = h.get("/api/me/mcp-grants",Some(&cookie)).await;
        assert_eq!(grants.status(),200);
        let grants: Value = grants.json().await.unwrap();
        let grants = grants["data"]["grants"].as_array().unwrap();
        assert_eq!(grants.len(),1);
        let approved = &grants[0];
        assert_eq!(approved["access"],if write {"read_write"} else {"read"});
        assert_eq!(approved["permission_version"],2);
        for flag in ["allow_review","allow_media","allow_backups"] { assert!(approved.get(flag).is_none()); }
        let db = rusqlite::Connection::open(h.database()).unwrap();
        assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM oauth_permissions_v2 WHERE grant_id=?1",[approved["id"].as_str().unwrap()],|r|r.get(0)).unwrap(),1);
        drop(db);
        assert_eq!(h.post(&format!("/api/me/mcp-grants/{}/revoke",approved["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
        for token in [&tokens,&rotated] {
            assert_eq!(request(&h,&c,token["access_token"].as_str().unwrap(),"2025-11-25","get_cards",json!({"card_ids":[generated::BIG_ID]})).send().await.unwrap().status(),401);
        }
        refresh.insert("refresh_token".into(),rotated["refresh_token"].as_str().unwrap().into());
        assert_eq!(c.post(format!("{}/oauth/token",h.base)).header("content-type","application/x-www-form-urlencoded").body(encoded(&refresh)).send().await.unwrap().status(),400);
        let db = rusqlite::Connection::open(h.database()).unwrap();
        assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM oauth_permissions_v2 WHERE grant_id=?1",[approved["id"].as_str().unwrap()],|r|r.get(0)).unwrap(),0);
        drop(db); h.stop().await;
    }
}

#[tokio::test]
async fn native_previews_keep_unversioned_read_and_read_write_text_only_without_management() {
    let h = Harness::new().await; let c = local_client(); let identity = h.setup().await;
    let cookie = h.login("root.admin",PASSWORD).await;
    let path = collection(&h,identity["id"].as_str().unwrap()); set_front(&path,FRONT);
    upload(&h,&c,"root.admin",&[("pixel.bin",attachment_formats::gif()),("voice.wav",attachment_formats::wav())]).await;
    let historical_write = grant(&h,&c,&cookie,true,false).await;
    let read = grant(&h,&c,&cookie,false,false).await;
    // A later v2 consent on the same account must not upgrade either old grant.
    let fresh = media_grant(&h,&c,&cookie,false).await;
    for token in [&historical_write,&read] {
        let capabilities = note_write_tool(&h,&c,token["access_token"].as_str().unwrap(),"get_capabilities",json!({})).await;
        assert_eq!(capabilities["granted_scopes"],json!(token["scope"].as_str().unwrap().split(' ').collect::<Vec<_>>()));
        assert_eq!(capabilities["modes"]["management"],false);
        assert_eq!(capabilities["modes"]["preview_media"],false);
    }
    for revision in ["2026-07-28","2025-11-25"] {
        let current = result(request(&h,&c,fresh["access_token"].as_str().unwrap(),revision,"get_cards",json!({"card_ids":[generated::BIG_ID]})).send().await.unwrap()).await;
        assert_full_media(&current,&attachment_formats::gif(),&attachment_formats::wav());
        for (name,args) in preview_tools().into_iter().chain([("get_cards",json!({"latest_count":2}))]) {
            for token in [&historical_write,&read] {
                let denied = result(request(&h,&c,token["access_token"].as_str().unwrap(),revision,name,args.clone()).send().await.unwrap()).await;
                assert!(denied["_meta"].get("previewMedia").is_none());
            }
        }
        let latest = result(request(&h,&c,read["access_token"].as_str().unwrap(),revision,"get_cards",json!({"latest_count":1})).send().await.unwrap()).await;
        let data = &latest["structuredContent"];
        assert_eq!(data["cards"].as_array().unwrap().len(),1);
        assert_eq!(data["cards"][0]["card_id"],"9007199254740994");
        assert_eq!(data["cards"][0]["note_id"],generated::BIG_ID);
        assert_eq!(data["cards"][0]["current_deck_id"],"3");
        assert_eq!(data["cards"][0]["home_deck_id"],"2");
        assert_eq!(data["card_previews"].as_array().unwrap().len(),1);
        assert_eq!(data["card_previews"][0]["card_id"],"9007199254740994");
        assert_eq!(data["missing_card_ids"],json!([]));
        assert!(latest["_meta"].get("previewMedia").is_none());
        for (token,reconnect) in [(&historical_write,true),(&read,false)] {
            assert_permission_denied(&h,&c,token["access_token"].as_str().unwrap(),revision,false,reconnect).await;
        }
    }
    let db = rusqlite::Connection::open(h.database()).unwrap();
    assert_eq!(db.query_row::<i64,_,_>("SELECT count(*) FROM oauth_permissions_v2",[],|r|r.get(0)).unwrap(),1);
    drop(db);
    h.stop().await;
}

#[tokio::test]
async fn native_previews_isolate_missing_and_member_specific_media() {
    let h = Harness::new().await; let c = local_client(); let identity = h.setup().await;
    let cookie = h.login("root.admin",PASSWORD).await;
    let path = collection(&h,identity["id"].as_str().unwrap()); set_front(&path,FRONT);
    let member = h.member(&cookie,"preview.member").await;
    let member_cookie = h.login("preview.member",PASSWORD).await;
    let member_path = collection(&h,member["id"].as_str().unwrap()); set_front(&member_path,FRONT);
    let gif = attachment_formats::gif(); let wav = attachment_formats::wav();
    upload(&h,&c,"root.admin",&[("pixel.bin",gif.clone()),("voice.wav",wav.clone()),("unreferenced.gif",gif)]).await;
    let other = media_grant(&h,&c,&member_cookie,true).await;
    for revision in ["2026-07-28","2025-11-25"] {
        for (name,args) in preview_tools() {
            let missing = result(request(&h,&c,other["access_token"].as_str().unwrap(),revision,name,args).send().await.unwrap()).await;
            assert!(missing["_meta"].get("previewMedia").is_none());
        }
    }
    let mut other_wav = wav; *other_wav.last_mut().unwrap() = 1;
    upload(&h,&c,"preview.member",&[("voice.wav",other_wav.clone())]).await;
    for revision in ["2026-07-28","2025-11-25"] {
        for (name,args) in preview_tools() {
            let isolated = result(request(&h,&c,other["access_token"].as_str().unwrap(),revision,name,args).send().await.unwrap()).await;
            let media = isolated["_meta"]["previewMedia"].as_object().unwrap(); assert_eq!(media.len(),1);
            assert_eq!(media["voice.wav"].as_object().unwrap().len(),2);
            assert_eq!(media["voice.wav"]["mime"],"audio/wav");
            assert_eq!(STANDARD.decode(media["voice.wav"]["data"].as_str().unwrap()).unwrap(),other_wav);
            assert_eq!(media["voice.wav"]["data"],STANDARD.encode(&other_wav));
            assert!(!isolated["content"][0]["text"].as_str().unwrap().contains(media["voice.wav"]["data"].as_str().unwrap()));
        }
    }
    h.stop().await;
}

#[cfg(feature = "test-hooks")]
#[tokio::test]
async fn native_preview_media_rechecks_authority_epoch_publication_and_index_after_byte_work() {
    for mutation in ["revoke","expiry","reset","publication","media","flag"] {
        let h = Harness::new().await; let c = local_client(); let identity = h.setup().await;
        let cookie = h.login("root.admin",PASSWORD).await; let id = identity["id"].as_str().unwrap();
        let path = collection(&h,id); set_front(&path,"<img src=pixel.gif>");
        upload(&h,&c,"root.admin",&[("pixel.gif",attachment_formats::gif())]).await;
        let tokens = media_grant(&h,&c,&cookie,true).await;
        let pause = h.service.hooks.arm("mcp_preview_media_before_release");
        let request = request(&h,&c,tokens["access_token"].as_str().unwrap(),"2025-11-25","get_cards",json!({"card_ids":[generated::BIG_ID]}));
        let reading = tokio::spawn(async move { request.send().await.unwrap() });
        tokio::time::timeout(std::time::Duration::from_secs(10),pause.arrived()).await.unwrap();
        match mutation {
            "revoke" => {
                let grants: Value = h.get("/api/me/mcp-grants",Some(&cookie)).await.json().await.unwrap();
                assert_eq!(h.post(&format!("/api/me/mcp-grants/{}/revoke",grants["data"]["grants"][0]["id"].as_str().unwrap()),json!({}),Some(&cookie)).await.status(),200);
            },
            "expiry" => { rusqlite::Connection::open(h.database()).unwrap().execute("UPDATE oauth_tokens SET expires_at=0 WHERE kind='access'",[]).unwrap(); },
            "flag" => { rusqlite::Connection::open(h.database()).unwrap().execute("DELETE FROM oauth_permissions_v2",[]).unwrap(); },
            "reset" => { assert_eq!(h.post(&format!("/api/admin/accounts/{id}/reset-data"),json!({}),Some(&cookie)).await.status(),200); },
            "media" => { upload(&h,&c,"root.admin",&[("pixel.gif",attachment_formats::wav())]).await; },
            "publication" => {
                use std::os::unix::fs::OpenOptionsExt;
                let replacement = h.temp.path().join("preview-replacement.anki2");
                std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&replacement).unwrap();
                meguri_sync_server::collection::schema::create_blank(&replacement,123,456).unwrap();
                let key = native_exchange(&h,&c,"hostKey","",json!({"u":"root.admin","p":PASSWORD})).await["key"].as_str().unwrap().to_owned();
                let response = c.post(format!("{}/sync/upload",h.base)).header("anki-sync",json!({"v":11,"k":key,"c":"synthetic-preview","s":""}).to_string())
                    .body(zstd::stream::encode_all(std::fs::read(replacement).unwrap().as_slice(),0).unwrap()).send().await.unwrap();
                assert_eq!(response.status(),200);
                assert_eq!(zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap(),b"OK");
            },
            _ => unreachable!(),
        }
        pause.resume();
        let response = tokio::time::timeout(std::time::Duration::from_secs(15),reading).await.unwrap().unwrap();
        if matches!(mutation,"publication" | "media") {
            assert_eq!(response.status(),200);
            let body: Value = response.json().await.unwrap();
            assert_eq!(body["result"]["isError"],true);
            assert_eq!(body["result"]["structuredContent"]["error"]["code"],"conflict");
            assert!(body["result"]["_meta"].get("previewMedia").is_none());
        } else {
            assert_eq!(response.status(),401);
        }
        h.stop().await;
    }
}

fn large_wav(size: usize) -> Vec<u8> {
    let mut wav = attachment_formats::wav();
    let payload = size - wav.len() - 8;
    assert_eq!(payload % 2,0);
    wav.extend_from_slice(b"JUNK"); wav.extend_from_slice(&(payload as u32).to_le_bytes()); wav.resize(size,0);
    wav[4..8].copy_from_slice(&((size - 8) as u32).to_le_bytes()); wav
}
#[tokio::test]
async fn native_preview_media_omits_unsafe_corrupt_and_overbudget_blobs_without_losing_cards() {
    let h = Harness::new().await; let c = local_client(); let identity = h.setup().await;
    let cookie = h.login("root.admin",PASSWORD).await; let id = identity["id"].as_str().unwrap();
    let path = collection(&h,id);
    let tokens = media_grant(&h,&c,&cookie,true).await; let access = tokens["access_token"].as_str().unwrap();
    upload(&h,&c,"root.admin",&[("svg.png",b"<svg xmlns='http://www.w3.org/2000/svg'></svg>".to_vec()),
        ("bad.png",b"\x89PNG\r\n\x1a\n".to_vec()),("pdf.gif",attachment_formats::pdf()),("corrupt.gif",attachment_formats::gif()),
        ("large0.wav",large_wav(1024*1024)),("large1.wav",large_wav(1024*1024)),("too-large.wav",large_wav(2*1024*1024+2)),("tiny.gif",attachment_formats::gif())]).await;
    let db = rusqlite::Connection::open(h.database()).unwrap();
    let blob: String = db.query_row("SELECT blob FROM media_names WHERE account_id=?1 AND name='corrupt.gif'",[id],|r|r.get(0)).unwrap();
    let mut corrupt = attachment_formats::gif(); corrupt[13] ^= 1;
    std::fs::write(h.path().join("state/accounts").join(id).join("media").join(blob),corrupt).unwrap();
    set_front(&path,"<img src=svg.png><img src=bad.png><img src=pdf.gif><img src=corrupt.gif><img src=tiny.gif>");
    let args = json!({"card_ids":[generated::BIG_ID]});
    let got = result(request(&h,&c,access,"2025-11-25","get_cards",args.clone()).send().await.unwrap()).await;
    assert_eq!(got["_meta"]["previewMedia"].as_object().unwrap().keys().collect::<Vec<_>>(),["tiny.gif"]);
    set_front(&path,"[sound:too-large.wav][sound:large0.wav][sound:large1.wav][sound:tiny.gif]");
    let got = result(request(&h,&c,access,"2026-07-28","get_cards",args).send().await.unwrap()).await;
    assert_eq!(got["structuredContent"]["cards"].as_array().unwrap().len(),1);
    assert_eq!(got["structuredContent"]["card_previews"].as_array().unwrap().len(),1);
    let media = got["_meta"]["previewMedia"].as_object().unwrap();
    assert_eq!(media.len(),1); assert!(media.contains_key("large0.wav"));
    assert_eq!(STANDARD.decode(media["large0.wav"]["data"].as_str().unwrap()).unwrap().len(),1024*1024);
    drop(db); h.stop().await;
}
