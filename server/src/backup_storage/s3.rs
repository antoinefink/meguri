// SPDX-License-Identifier: MIT
//! Original, deliberately small path-style SigV4 transport. No SDK, redirects,
//! environment proxies, optional S3 APIs, ETag assumptions or unbounded bodies.
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use reqwest::{Client, Method, StatusCode};
use serde::Deserialize;
use std::time::Duration;

// On-disk format constant: changing this requires a new object format.
pub(crate) const CHUNK_BYTES: u64 = 4 * 1024 * 1024;
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key_id: String,
    pub secret_access_key: String,
}
// Deliberately no Debug or Serialize for credential-bearing types.
pub(crate) fn unavailable() -> Error { Error::new("backup_storage_unavailable") }
fn invalid() -> Error { Error::new("invalid_request") }
pub(crate) fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b|format!("{b:02x}")).collect() }
fn hash(bytes: &[u8]) -> String { hex(&Sha256::digest(bytes)) }
fn segment(value: &str) -> bool {
    !value.is_empty() && value != "." && value != ".."
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
}
impl Destination {
    pub(crate) fn validate(&self) -> Result<()> {
        let raw = &self.endpoint;
        if raw.len()>2048 || !raw.is_ascii() || raw.bytes().any(|b| b<=32 || b>=127)
            || raw.contains(['%', '\\', '?', '#', '@']) { return Err(invalid()); }
        let url = url::Url::parse(raw).map_err(|_|invalid())?;
        let loopback = cfg!(feature="test-hooks") && url.scheme()=="http"
            && url.host_str().and_then(|h|h.trim_matches(['[',']']).parse::<std::net::IpAddr>().ok()).is_some_and(|ip|ip.is_loopback());
        if (url.scheme()!="https" && !loopback) || url.host_str().is_none()
            || !url.username().is_empty() || url.password().is_some() { return Err(invalid()); }
        // Inspect the original path before URL normalization can hide dot segments.
        let rest = raw.split_once("://").ok_or_else(invalid)?.1;
        if let Some((_,path)) = rest.split_once('/') {
            if path.starts_with('/') || path.contains("//") {return Err(invalid());}
            let path=path.strip_suffix('/').unwrap_or(path);
            if !path.is_empty() && !path.split('/').all(segment) { return Err(invalid()); }
        }
        let b=&self.bucket;
        if !(3..=63).contains(&b.len()) || !b.bytes().all(|v|v.is_ascii_lowercase() || v.is_ascii_digit() || b".-".contains(&v))
            || !b.as_bytes()[0].is_ascii_alphanumeric() || !b.as_bytes()[b.len()-1].is_ascii_alphanumeric()
            || b.contains("..") || b.contains(".-") || b.contains("-.") || b.parse::<std::net::Ipv4Addr>().is_ok()
            || ["xn--","sthree-","amzn-s3-demo-"].iter().any(|p|b.starts_with(p))
            || ["-s3alias","--ol-s3",".mrap","--x-s3","--table-s3"].iter().any(|p|b.ends_with(p))
            || !(1..=64).contains(&self.region.len()) || !self.region.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'-')
            || !(1..=128).contains(&self.access_key_id.len()) || !self.access_key_id.bytes().all(|b|b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || !(1..=128).contains(&self.secret_access_key.len()) || !self.secret_access_key.bytes().all(|b|(33..=126).contains(&b)) {
            return Err(invalid());
        }
        Ok(())
    }
}
fn hmac(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut block=[0u8;64];
    if key.len()>64 { block[..32].copy_from_slice(&Sha256::digest(key)); }
    else { block[..key.len()].copy_from_slice(key); }
    let mut inner=Sha256::new(); inner.update(block.map(|b|b^0x36)); inner.update(message);
    let mut outer=Sha256::new(); outer.update(block.map(|b|b^0x5c)); outer.update(inner.finalize());
    outer.finalize().to_vec()
}
fn signature(secret: &str, day: &str, region: &str, to_sign: &str) -> String {
    let date=hmac(format!("AWS4{secret}").as_bytes(),day.as_bytes());
    let region=hmac(&date,region.as_bytes());
    let service=hmac(&region,b"s3");
    hex(&hmac(&hmac(&service,b"aws4_request"),to_sign.as_bytes()))
}
pub(crate) struct S3 { destination: Destination, client: Client }
impl S3 {
    pub(crate) fn new(destination: Destination) -> Result<Self> {
        destination.validate()?;
        let client=Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60))
            .build().map_err(|_|unavailable())?;
        Ok(Self {destination,client})
    }
    async fn request(&self, method: Method, key: &str, bytes: Vec<u8>, expected: StatusCode, bound: u64) -> Result<Vec<u8>> {
        if key.len()>1024 || !key.split('/').all(segment) || bound>CHUNK_BYTES { return Err(invalid()); }
        let d=&self.destination;
        let url=url::Url::parse(&format!("{}/{}/{}",d.endpoint.trim_end_matches('/'),d.bucket,key)).map_err(|_|invalid())?;
        let host=url[url::Position::BeforeHost..url::Position::AfterPort].to_owned();
        let now=time::OffsetDateTime::now_utc();
        let day=format!("{:04}{:02}{:02}",now.year(),u8::from(now.month()),now.day());
        let stamp=format!("{day}T{:02}{:02}{:02}Z",now.hour(),now.minute(),now.second());
        let payload=hash(&bytes);
        let headers=format!("host:{host}\nx-amz-content-sha256:{payload}\nx-amz-date:{stamp}\n");
        let signed="host;x-amz-content-sha256;x-amz-date";
        let canonical=format!("{}\n{}\n\n{headers}\n{signed}\n{payload}",method.as_str(),url.path());
        let scope=format!("{day}/{}/s3/aws4_request",d.region);
        let to_sign=format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",hash(canonical.as_bytes()));
        let auth=format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed}, Signature={}",d.access_key_id,signature(&d.secret_access_key,&day,&d.region,&to_sign));
        let mut response=self.client.request(method,url).header("host",host).header("x-amz-date",stamp)
            .header("x-amz-content-sha256",payload).header("authorization",auth).body(bytes)
            .send().await.map_err(|_|unavailable())?;
        if response.status()!=expected || response.content_length().is_some_and(|n|n>bound) {return Err(unavailable());}
        let mut result=Vec::new();
        while let Some(chunk)=response.chunk().await.map_err(|_|unavailable())? {
            if (result.len() as u64).checked_add(chunk.len() as u64).is_none_or(|n|n>bound) {return Err(unavailable());}
            result.extend_from_slice(&chunk);
        }
        Ok(result)
    }
    pub(crate) async fn put(&self,key: &str,bytes: Vec<u8>) -> Result<()> {
        if bytes.is_empty() || bytes.len() as u64>CHUNK_BYTES {return Err(invalid());}
        self.request(Method::PUT,key,bytes,StatusCode::OK,0).await.map(|_|())
    }
    pub(crate) async fn get(&self,key: &str,bytes: u64) -> Result<Vec<u8>> {
        let result=self.request(Method::GET,key,Vec::new(),StatusCode::OK,bytes).await?;
        if result.len() as u64!=bytes {return Err(unavailable());} Ok(result)
    }
    pub(crate) async fn delete(&self,key: &str) -> Result<()> {
        self.request(Method::DELETE,key,Vec::new(),StatusCode::NO_CONTENT,0).await.map(|_|())
    }
    pub(crate) async fn probe(&self, namespace: &str) -> Result<()> {
        crate::crypto::bearer(namespace).map_err(|_|invalid())?;
        let key=format!("{namespace}/probe/{}",crate::crypto::random_token()?);
        let bytes=b"Meguri backup storage probe v1\n";
        // A timeout can follow an accepted PUT: always attempt cleanup.
        let uploaded=self.put(&key,bytes.to_vec()).await;
        let verified=match uploaded {
            Ok(())=> self.get(&key,bytes.len() as u64).await.and_then(|v|if v==bytes {Ok(())} else {Err(unavailable())}),
            Err(e)=>Err(e),
        };
        let deleted=self.delete(&key).await;
        verified.and(deleted)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aws_published_iam_signing_example_and_rfc4231_hmac() {
        // AWS IAM SigV4 example's published string-to-sign; same key derivation
        // as S3, with iam substituted here to independently pin each stage.
        let date=hmac(b"AWS4wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",b"20150830");
        let region=hmac(&date,b"us-east-1");
        let service=hmac(&region,b"iam");
        let key=hmac(&service,b"aws4_request");
        assert_eq!(hex(&hmac(&key,b"AWS4-HMAC-SHA256\n20150830T123600Z\n20150830/us-east-1/iam/aws4_request\nf536975d06c0309214f805bb90ccff089219ecd68b2577efef23edd43b7e1a59")),
            "5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7");
        assert_eq!(hex(&hmac(&[0x0b;20],b"Hi There")),"b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    }
    #[test]
    fn endpoint_validation_precedes_transport() {
        let mut d=Destination {endpoint:"https://example.test:9443/s3/prefix".into(),bucket:"my.bucket-1".into(),region:"auto".into(),access_key_id:"synthetic-key".into(),secret_access_key:"synthetic-secret".into()};
        assert!(d.validate().is_ok());
        for endpoint in ["http://example.test","https://u:p@example.test","https://example.test/a/../b","https://example.test/a//b","https://example.test/%252e","https://example.test/?q=1","https://example.test/#x","https://example.test/a\\b"] {
            d.endpoint=endpoint.into(); assert!(d.validate().is_err());
        }
    }
}
