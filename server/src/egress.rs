// SPDX-License-Identifier: MIT
//! One restricted HTTPS GET for addresses that others choose (M8, M19).
//! Failures never carry request errors, URLs or addresses.
use std::{net::{IpAddr, SocketAddr}, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    Dns,
    Address,
    Client,
    Timeout,
    Request,
    /// The host answered that it cannot serve now: 429 or 5xx.
    Busy,
    /// Anything but a complete 200 answer without a content encoding.
    Response,
    ContentType,
    Body,
    TooLarge,
}
pub(crate) struct Get {
    pub url: url::Url,
    pub limit: Duration,
    pub maximum: usize,
    pub json: bool,
    #[cfg(any(test, feature = "test-hooks"))]
    pub fixture: Option<Fixture>,
}
/// Synthetic network for tests: the DNS answers still go through the checks
/// below, then the connection reaches a loopback server without TLS.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone)]
pub struct Fixture {
    pub answers: Vec<IpAddr>,
    pub server: SocketAddr,
}

pub(crate) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let n = u32::from(ip);
            // Includes private, shared, loopback, link-local, documentation,
            // benchmarking, multicast and reserved ranges. Fail closed on special use.
            ![(0,8),(0x0a000000,8),(0x64400000,10),(0x7f000000,8),(0xa9fe0000,16),
                (0xac100000,12),(0xc0000000,24),(0xc0000200,24),(0xc0586300,24),
                (0xc0a80000,16),(0xc6120000,15),(0xc6336400,24),(0xcb007100,24),
                (0xe0000000,3)].iter().any(|&(base,bits)| n >> (32-bits) == base >> (32-bits))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            s[0] & 0xe000 == 0x2000 && !(s[0] == 0x2001 && s[1] < 0x0200)
                && !(s[0] == 0x2001 && s[1] == 0x0db8) && s[0] != 0x2002 && s[0] != 0x3ffe
                && !(s[0] == 0x3fff && s[1] < 0x1000)
        }
    }
}
fn checked_addresses(resolved: impl Iterator<Item = SocketAddr>) -> Result<Vec<SocketAddr>, Failure> {
    let mut addresses = Vec::new();
    for address in resolved {
        if addresses.len() >= 16 || !public(address.ip()) { return Err(Failure::Address); }
        if !addresses.contains(&address) { addresses.push(address); }
    }
    if addresses.is_empty() { return Err(Failure::Address); }
    Ok(addresses)
}
/// The caller has checked the URL: HTTPS, port 443, a hostname, no user info.
pub(crate) async fn get(request: Get) -> Result<Vec<u8>, Failure> {
    let limit = request.limit;
    tokio::time::timeout(limit, async move {
        let Get { url, limit, maximum, json, .. } = request;
        let host = url.host_str().ok_or(Failure::Dns)?.to_owned();
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(Fixture { answers, server }) = request.fixture {
            checked_addresses(answers.into_iter().map(|ip| SocketAddr::new(ip,443)))?;
            let mut url = url;
            url.set_scheme("http").map_err(|_| Failure::Client)?;
            url.set_port(Some(server.port())).map_err(|_| Failure::Client)?;
            return send(url, &host, &[server], false, limit, maximum, json).await;
        }
        let resolved = tokio::net::lookup_host((host.as_str(),443)).await.map_err(|_| Failure::Dns)?;
        let addresses = checked_addresses(resolved)?;
        send(url, &host, &addresses, true, limit, maximum, json).await
    }).await.map_err(|_| Failure::Timeout)?
}
async fn send(url: url::Url, host: &str, addresses: &[SocketAddr], https: bool, limit: Duration, maximum: usize, json: bool) -> Result<Vec<u8>, Failure> {
    // Per-request DNS overrides pin every connection to checked answers.
    // The URL host remains intact for SNI and certificate hostname checks.
    let client = reqwest::Client::builder().https_only(https).no_proxy()
        .redirect(reqwest::redirect::Policy::none()).no_gzip().no_brotli().no_deflate().no_zstd()
        .timeout(limit).resolve_to_addrs(host,addresses)
        .build().map_err(|_| Failure::Client)?;
    let mut request = client.get(url).header("accept-encoding","identity");
    if json { request = request.header("accept","application/json"); }
    let response = request.send().await.map_err(|e| failed(e,Failure::Request))?;
    collect(response,maximum,json).await
}
fn failed(error: reqwest::Error, stage: Failure) -> Failure {
    if error.is_timeout() { Failure::Timeout } else { stage }
}
fn json_type(headers: &reqwest::header::HeaderMap) -> bool {
    let mut values = headers.get_all("content-type").iter();
    let (Some(value), None) = (values.next(), values.next()) else { return false; };
    let Ok(value) = value.to_str() else { return false; };
    let kind = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    kind == "application/json" || kind.strip_prefix("application/").and_then(|k| k.strip_suffix("+json"))
        .is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b)))
}
async fn collect(mut response: reqwest::Response, maximum: usize, json: bool) -> Result<Vec<u8>, Failure> {
    if response.status().is_server_error() || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS { return Err(Failure::Busy); }
    if response.status() != reqwest::StatusCode::OK || response.headers().contains_key("content-encoding")
        || response.content_length().is_some_and(|n| n == 0 || n > maximum as u64) {
        return Err(Failure::Response);
    }
    if json && !json_type(response.headers()) { return Err(Failure::ContentType); }
    let expected = response.content_length();
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| failed(e,Failure::Body))? {
        if chunk.len() > maximum - bytes.len() { return Err(Failure::TooLarge); }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() || expected.is_some_and(|n|n != bytes.len() as u64) { return Err(Failure::Body); }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn special_addresses_are_not_public() {
        for ip in ["0.0.0.0","10.0.0.1","100.64.0.1","127.0.0.1","169.254.169.254","172.16.0.1","192.168.1.1","192.0.2.1","198.18.0.1","198.51.100.1","203.0.113.1","224.0.0.1","255.255.255.255","::","::1","::ffff:8.8.8.8","64:ff9b::808:808","2001:db8::1","2002:808:808::1","fc00::1","fe80::1","ff02::1","3fff::1"] { assert!(!public(ip.parse().unwrap()),"{ip}"); }
        for ip in ["8.8.8.8","1.1.1.1","2606:4700:4700::1111"] { assert!(public(ip.parse().unwrap())); }
    }
    #[test]
    fn one_special_answer_refuses_the_whole_name() {
        for addresses in [vec![],vec!["127.0.0.1:443".parse().unwrap()],
            vec!["8.8.8.8:443".parse().unwrap(),"192.168.1.1:443".parse().unwrap()]] {
            assert_eq!(checked_addresses(addresses.into_iter()),Err(Failure::Address));
        }
        let address="8.8.8.8:443".parse().unwrap();
        assert_eq!(checked_addresses([address,address].into_iter()).unwrap(),vec![address]);
    }
    #[tokio::test]
    async fn responses_are_complete_bounded_and_of_the_requested_type() {
        for (status,failure) in [(206,Failure::Response),(302,Failure::Response),(403,Failure::Response),(429,Failure::Busy),(500,Failure::Busy)] {
            let response=axum::http::Response::builder().status(status)
                .header("location","https://generated-secret.example.test/private")
                .body(b"private response bytes".to_vec()).unwrap().into();
            assert_eq!(collect(response,1024,false).await,Err(failure));
        }
        let encoded=axum::http::Response::builder().header("content-encoding","identity")
            .body(vec![1u8]).unwrap().into();
        assert_eq!(collect(encoded,1024,false).await,Err(Failure::Response));
        for bytes in [vec![],vec![1u8;1025]] {
            let response=axum::http::Response::new(bytes).into();
            assert_eq!(collect(response,1024,false).await,Err(Failure::Response));
        }
        let bytes=b"generated bytes".to_vec();
        assert_eq!(collect(axum::http::Response::new(bytes.clone()).into(),1024,false).await.unwrap(),bytes);
        for (kind,accepted) in [("application/json",true),("Application/JSON; charset=utf-8",true),("application/oauth-client+json",true),
            ("application/+json",false),("text/json",false),("text/html",false),("application/jsonp",false)] {
            let response=axum::http::Response::builder().header("content-type",kind).body(bytes.clone()).unwrap().into();
            assert_eq!(collect(response,1024,true).await,if accepted {Ok(bytes.clone())} else {Err(Failure::ContentType)},"{kind}");
        }
        assert_eq!(collect(axum::http::Response::new(bytes).into(),1024,true).await,Err(Failure::ContentType));
        let error=reqwest::Client::new().get("https://[generated-private-error").build().unwrap_err();
        assert_eq!(failed(error,Failure::Request),Failure::Request);
    }
}
