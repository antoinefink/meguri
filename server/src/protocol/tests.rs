// SPDX-License-Identifier: MIT
use super::*;
use axum::body::{Bytes, to_bytes};
use http_body::{Body as HttpBody, Frame};
use std::{io, pin::Pin, task::{Context, Poll}, time::Duration};
use tokio::sync::{mpsc, oneshot};

async fn fixture() -> (tempfile::TempDir, Arc<Service>) {
    let temp=tempfile::tempdir().unwrap();
    let mut root=crate::DataRoot::acquire(&temp.path().join("owner"),true).unwrap();
    root.init().unwrap();
    let service=Service::open(root,crate::Config::new("https://example.test","127.0.0.1:0".parse().unwrap()).unwrap()).await.unwrap();
    (temp,service)
}
fn request(method:&str,key:&str,body:Body)->Request {
    let mut r=Request::builder().method(Method::POST).uri(format!("/sync/{method}"))
        .header("anki-sync",serde_json::json!({"v":11,"k":key,"c":"synthetic","s":"test-round"}).to_string())
        .body(body).unwrap();
    r.extensions_mut().insert(ConnectInfo("127.0.0.1:1234".parse::<SocketAddr>().unwrap()));
    r
}
async fn code(response:Response,status:StatusCode,code:&str) {
    assert_eq!(response.status(),status);
    assert_eq!(response.headers()["connection"],"close");
    assert_eq!(to_bytes(response.into_body(),1024).await.unwrap().as_ref(),code.as_bytes());
}
struct Controlled {
    rx:mpsc::UnboundedReceiver<Bytes>,
    pending:Option<oneshot::Sender<()>>,
    delivered:mpsc::UnboundedSender<()>,
}
impl HttpBody for Controlled {
    type Data=Bytes;
    type Error=io::Error;
    fn poll_frame(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<Option<io::Result<Frame<Bytes>>>> {
        match self.rx.poll_recv(cx) {
            Poll::Ready(Some(bytes))=> {
                let _=self.delivered.send(());
                Poll::Ready(Some(Ok(Frame::data(bytes))))
            },
            Poll::Ready(None)=>Poll::Ready(None),
            Poll::Pending=> {
                if let Some(tx)=self.pending.take() {let _=tx.send(());}
                Poll::Pending
            },
        }
    }
}
fn controlled()->(Body,mpsc::UnboundedSender<Bytes>,oneshot::Receiver<()>,mpsc::UnboundedReceiver<()>) {
    let (tx,rx)=mpsc::unbounded_channel();
    let (pending,arrived)=oneshot::channel();
    let (delivered,read)=mpsc::unbounded_channel();
    (Body::new(Controlled {rx,pending:Some(pending),delivered}),tx,arrived,read)
}
#[tokio::test]
async fn malformed_hostkey_bodies_spend_the_client_budget_before_parsing() {
    let (_temp,service)=fixture().await;
    for _ in 0..20 {
        let body=zstd::stream::encode_all(b"not JSON".as_slice(),0).unwrap();
        code(handle(service.clone(),request("hostKey","",Body::from(body))).await,StatusCode::BAD_REQUEST,"invalid_request").await;
    }
    // Even an unread body is refused once the budget is spent.
    let (body,_tx,mut arrived,_read)=controlled();
    let response=handle(service,request("hostKey","",body)).await;
    let retry:u64=response.headers()["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((1..=300).contains(&retry));
    assert!(matches!(arrived.try_recv(),Err(oneshot::error::TryRecvError::Empty)));
    code(response,StatusCode::TOO_MANY_REQUESTS,"rate_limited").await;
}
#[tokio::test]
async fn parsed_hostkey_charges_client_and_canonical_username_once() {
    let (_temp,service)=fixture().await;
    // Invalid username syntax avoids hashing while exercising parsed login
    // admission. Case and whitespace still share the username counter.
    for name in [" ab ","AB"].into_iter().cycle().take(10) {
        let bytes=serde_json::to_vec(&serde_json::json!({"u":name,"p":"synthetic password"})).unwrap();
        let body=zstd::stream::encode_all(bytes.as_slice(),0).unwrap();
        code(handle(service.clone(),request("hostKey","",Body::from(body))).await,StatusCode::FORBIDDEN,"authentication_failed").await;
    }
    assert_eq!(service.native_login("192.0.2.1".parse().unwrap(),"ab","synthetic password".into()).await.unwrap_err().code,"rate_limited");
    // Ten parsed bodies leave ten of this client's twenty attempts available.
    for _ in 0..10 {
        let body=zstd::stream::encode_all(b"not JSON".as_slice(),0).unwrap();
        code(handle(service.clone(),request("hostKey","",Body::from(body))).await,StatusCode::BAD_REQUEST,"invalid_request").await;
    }
    code(handle(service,request("hostKey","",Body::empty())).await,StatusCode::TOO_MANY_REQUESTS,"rate_limited").await;
}
/// Delivers `wire` in two frames, the second only after the first was read.
async fn split_hostkey(wire:Vec<u8>)->Response {
    let (_temp,service)=fixture().await;
    let (body,tx,_arrived,mut read)=controlled();
    let task=tokio::spawn(handle(service,request("hostKey","",body)));
    let (first,rest)=wire.split_at(wire.len()/2);
    tx.send(Bytes::copy_from_slice(first)).unwrap();
    read.recv().await.unwrap();
    tx.send(Bytes::copy_from_slice(rest)).unwrap();
    drop(tx);
    task.await.unwrap()
}
#[tokio::test]
async fn split_oversized_hostkey_body_is_refused_by_its_wire_size() {
    // A skippable frame keeps the stream valid and its decoded size small.
    let end=zstd::stream::encode_all(b"{}".as_slice(),0).unwrap();
    let skipped=16*1024+1-8-end.len();
    let mut wire=0x184D_2A50u32.to_le_bytes().to_vec();
    wire.extend((skipped as u32).to_le_bytes());
    wire.resize(8+skipped,0);
    wire.extend(end);
    assert_eq!(wire.len(),16*1024+1);
    code(split_hostkey(wire).await,StatusCode::PAYLOAD_TOO_LARGE,"request_too_large").await;
}
#[tokio::test]
async fn slow_drip_hostkey_has_a_total_deadline_despite_progress() {
    let (_temp,service)=fixture().await;
    let (body,tx,arrived,mut read)=controlled();
    tokio::time::pause();
    let started=tokio::time::Instant::now();
    let task=tokio::spawn(handle(service,request("hostKey","",body)));
    arrived.await.unwrap();
    let compressed=zstd::stream::encode_all(b"{}".as_slice(),0).unwrap();
    for byte in compressed.iter().take(3) {
        tokio::time::advance(Duration::from_secs(3)).await;
        tx.send(Bytes::copy_from_slice(&[*byte])).unwrap();
        read.recv().await.unwrap();
        assert!(!task.is_finished());
    }
    // Timers fire on the first whole millisecond at or after their deadline, and
    // the blocked decoder thread keeps the paused clock from advancing itself.
    tokio::time::advance(Duration::from_millis(1001)).await;
    let response=task.await.unwrap();
    assert_eq!(tokio::time::Instant::now()-started,Duration::from_millis(10_001));
    code(response,StatusCode::BAD_REQUEST,"invalid_request").await;
}
#[tokio::test]
async fn four_pending_hostkey_bodies_leave_authenticated_ingress_available() {
    let (_temp,service)=fixture().await;
    let token=service.metadata.files(|root|Ok(std::fs::read_to_string(root.setup_file())?)).await.unwrap();
    let ip="192.0.2.1".parse().unwrap();
    service.claim(ip,"setup",token.trim().into(),"synthetic","synthetic password".into()).await.unwrap();
    let (_,key)=service.native_login(ip,"synthetic","synthetic password".into()).await.unwrap();
    let mut tasks=Vec::new();let mut senders=Vec::new();
    for _ in 0..4 {
        let (body,tx,arrived,_read)=controlled();
        tasks.push(tokio::spawn(handle(service.clone(),request("hostKey","",body))));
        senders.push(tx);arrived.await.unwrap();
    }
    // More refusals than the client's whole budget: none of them may spend it,
    // which the accepted request at the end of this test relies on.
    for _ in 0..20 {
        code(handle(service.clone(),request("hostKey","",Body::empty())).await,StatusCode::TOO_MANY_REQUESTS,"rate_limited").await;
    }
    let (body,_tx,mut arrived,_read)=controlled();
    let response=handle(service.clone(),request("hostKey","",body)).await;
    assert_eq!(response.headers()["retry-after"],"1");
    assert!(matches!(arrived.try_recv(),Err(oneshot::error::TryRecvError::Empty)));
    code(response,StatusCode::TOO_MANY_REQUESTS,"rate_limited").await;
    let body=zstd::stream::encode_all(br#"{"v":11,"cv":"synthetic"}"#.as_slice(),0).unwrap();
    let response=handle(service.clone(),request("meta",&key,Body::from(body))).await;
    assert_eq!(response.status(),StatusCode::OK);drop(response);
    // End the bodies but retain their responses: body sub-permits must already
    // be released while the ordinary ingress permits remain response-owned.
    drop(senders);
    let mut responses=Vec::new();
    for task in tasks {let response=task.await.unwrap();assert_eq!(response.status(),StatusCode::BAD_REQUEST);responses.push(response);}
    let (body,_tx,arrived,_read)=controlled();
    let task=tokio::spawn(handle(service.clone(),request("hostKey","",body)));
    arrived.await.unwrap();
    service.native_ingress.close();
    code(task.await.unwrap(),StatusCode::SERVICE_UNAVAILABLE,"admission_closed").await;
    drop(responses);
    service.native_ingress.idle().await;
}
