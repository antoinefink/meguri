// SPDX-License-Identifier: MIT
mod support;
use serde_json::json;
use support::*;

async fn native(h:&Harness,method:&str,key:&str,session:&str,bytes:Vec<u8>)->reqwest::Response {
    h.client.post(format!("{}/sync/{method}",h.base))
        .header("anki-sync",json!({"v":11,"k":key,"c":"synthetic","s":session}).to_string())
        .body(bytes).send().await.unwrap()
}
/// A flush before the end keeps the frame's content size unknown, as when a
/// client streams a body, so it declares the level's full window.
fn streamed(bytes:&[u8])->Vec<u8> {
    use std::io::Write;
    let mut encoder=zstd::stream::write::Encoder::new(Vec::new(),19).unwrap();
    let (first,rest)=bytes.split_at(bytes.len()/2);
    encoder.write_all(first).unwrap();encoder.flush().unwrap();
    encoder.write_all(rest).unwrap();encoder.finish().unwrap()
}
fn compressed(bytes:&[u8])->Vec<u8> {zstd::stream::encode_all(bytes,0).unwrap()}
/// A valid stream one byte over the wire limit that decodes to a small login: a
/// zstd skippable frame, then the login. Only the wire limit can refuse it,
/// however the network splits the body.
fn oversized_wire()->Vec<u8> {
    let login=compressed(br#"{"u":"synthetic","p":"synthetic password"}"#);
    let skipped=16*1024+1-8-login.len();
    let mut wire=0x184D_2A50u32.to_le_bytes().to_vec();
    wire.extend((skipped as u32).to_le_bytes());
    wire.resize(8+skipped,0);
    wire.extend(login);
    assert_eq!(wire.len(),16*1024+1);
    wire
}
async fn too_large(response:reqwest::Response) {
    assert_eq!(response.status(),413);
    assert_eq!(response.text().await.unwrap(),"request_too_large");
}
#[tokio::test]
async fn small_native_routes_bound_decoded_output_before_json_parsing() {
    let h=Harness::new().await;h.setup().await;
    let (_,key)=h.service.native_login(IP,"root.admin",PASSWORD.into()).await.unwrap();
    let valid=serde_json::to_vec(&json!({"u":"root.admin","p":"x".repeat(16*1024)})).unwrap();
    let invalid=vec![b'x';16*1024+1];
    for bytes in [&valid,&invalid] {
        let wire=compressed(bytes);assert!(wire.len()<16*1024);
        too_large(native(&h,"hostKey","","limits",wire).await).await;
    }
    for method in ["meta","download","start"] {
        too_large(native(&h,method,&key,"limits",compressed(&valid)).await).await;
    }
    // A finish body error retires its own round even before the phase check.
    let start=compressed(br#"{"minUsn":0,"lnewer":false,"graves":null}"#);
    assert_eq!(native(&h,"start",&key,"limits",start.clone()).await.status(),200);
    too_large(native(&h,"finish",&key,"limits",compressed(&valid)).await).await;
    assert_eq!(native(&h,"abort",&key,"limits",compressed(b"{}")).await.status(),409);
    // An oversized foreign start cannot retire the current owner's round.
    assert_eq!(native(&h,"start",&key,"owner",start).await.status(),200);
    too_large(native(&h,"start",&key,"foreign",compressed(&valid)).await).await;
    assert_eq!(native(&h,"abort",&key,"owner",compressed(b"{}")).await.status(),200);
    h.stop().await;
}
#[tokio::test]
async fn small_native_routes_accept_legitimate_unknown_size_high_window_frames() {
    let h=Harness::new().await;h.setup().await;
    // High compression levels advertise a window much larger than this tiny login.
    let bytes=serde_json::to_vec(&json!({"u":"root.admin","p":PASSWORD})).unwrap();
    let wire=streamed(&bytes);
    assert_eq!(wire[4]&0xe0,0,"client fixture must not pledge a content size");
    let window_log=10+(wire[5]>>3);
    assert!((15..=23).contains(&window_log),"fixture must declare a window larger than 16 KiB");
    let response=native(&h,"hostKey","","high-level",wire).await;
    assert_eq!(response.status(),200);
    let body=zstd::stream::decode_all(response.bytes().await.unwrap().as_ref()).unwrap();
    let key=serde_json::from_slice::<serde_json::Value>(&body).unwrap()["key"].as_str().unwrap().to_owned();
    assert_eq!(native(&h,"meta",&key,"high-level",streamed(br#"{"v":11,"cv":"synthetic"}"#)).await.status(),200);
    h.stop().await;
}

#[tokio::test]
async fn small_native_routes_enforce_compressed_and_lower_operator_limits() {
    let h=Harness::new().await;
    too_large(native(&h,"hostKey","","compressed",oversized_wire()).await).await;
    let mut temp=h.stop().await;
    for compressed_limit in [true,false] {
        let mut config=meguri_sync_server::Config::new(ORIGIN,"127.0.0.1:0".parse().unwrap()).unwrap();
        if compressed_limit {config.native_compressed_bytes=std::num::NonZeroU64::new(8).unwrap();}
        else {config.native_decompressed_bytes=std::num::NonZeroU64::new(8).unwrap();}
        let h=Harness::reopen_with_config(temp,config).await;
        let wire=compressed(br#"{"u":"synthetic","p":"synthetic password"}"#);
        too_large(native(&h,"hostKey","","operator-limit",wire).await).await;
        temp=h.stop().await;
    }
}
