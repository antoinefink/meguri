// SPDX-License-Identifier: MIT
//! Private restricted egress: never include reqwest errors or URLs in diagnostics.
use super::*;
use crate::egress::{self, Failure};
const HOST: &str = "files.oaiusercontent.com";
fn failed(detail: Detail) -> Error { unavailable().with_mcp_detail(detail) }
pub(super) fn target(value: &str) -> Result<url::Url> {
    if value.len() > 4096 { return Err(failed(Detail::AttachmentUrlLength)); }
    if value.bytes().any(|b|b.is_ascii_control() || b == b'\\') { return Err(failed(Detail::AttachmentUrlCharacters)); }
    let url = url::Url::parse(value).map_err(|_| failed(Detail::AttachmentUrlParse))?;
    if url.scheme() != "https" { return Err(failed(Detail::AttachmentUrlScheme)); }
    if url.host_str() != Some(HOST) { return Err(failed(Detail::AttachmentUrlHost)); }
    if url.port_or_known_default() != Some(443) { return Err(failed(Detail::AttachmentUrlPort)); }
    if !url.username().is_empty() || url.password().is_some() { return Err(failed(Detail::AttachmentUrlUserinfo)); }
    if url.fragment().is_some() { return Err(failed(Detail::AttachmentUrlFragment)); }
    // The third raw slash-separated segment can include a no-path query, as well
    // as empty user information normalized away by parsing. Retain the check and order.
    if value.split('/').nth(2).is_some_and(|a|a.contains('@')) { return Err(failed(Detail::AttachmentUrlRawAt)); }
    Ok(url)
}
pub(super) async fn fetch(value: &str, maximum: usize) -> Result<Vec<u8>> {
    let request = egress::Get { url:target(value)?, limit:Duration::from_secs(15), maximum, json:false,
        #[cfg(any(test, feature = "test-hooks"))]
        fixture:None };
    egress::get(request).await.map_err(refused)
}
fn refused(failure: Failure) -> Error {
    failed(match failure {
        Failure::Dns => Detail::AttachmentDns,
        Failure::Address => Detail::AttachmentAddress,
        Failure::Client => Detail::AttachmentHttpClient,
        Failure::Timeout => Detail::AttachmentTimeout,
        Failure::Request => Detail::AttachmentHttpRequest,
        Failure::Busy | Failure::Response | Failure::ContentType => Detail::AttachmentHttpResponse,
        Failure::Body => Detail::AttachmentBody,
        Failure::TooLarge => return invalid().with_mcp_detail(Detail::AttachmentBody),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_untrusted_urls_without_io() {
        for (value,detail) in [
            (format!("{}\\", "x".repeat(4096)),Detail::AttachmentUrlLength),
            ("https://files.oaiusercontent.com/x\n".into(),Detail::AttachmentUrlCharacters),
            ("http:\\untrusted.example.test".into(),Detail::AttachmentUrlCharacters),
            ("".into(),Detail::AttachmentUrlParse),
            ("https://[invalid-host".into(),Detail::AttachmentUrlParse),
            ("https://files.oaiusercontent.com:invalid/x".into(),Detail::AttachmentUrlParse),
            ("http://user@untrusted.example.test:444/x#secret".into(),Detail::AttachmentUrlScheme),
            ("https://files.oaiusercontent.com.evil.test:444/x#secret".into(),Detail::AttachmentUrlHost),
            ("https://127.0.0.1/x".into(),Detail::AttachmentUrlHost),
            ("https://user@files.oaiusercontent.com:444/x#secret".into(),Detail::AttachmentUrlPort),
            ("https://user@files.oaiusercontent.com/x#secret".into(),Detail::AttachmentUrlUserinfo),
            ("https://:secret@files.oaiusercontent.com/x".into(),Detail::AttachmentUrlUserinfo),
            ("https://files.oaiusercontent.com/x#secret".into(),Detail::AttachmentUrlFragment),
            ("https://files.oaiusercontent.com/x#".into(),Detail::AttachmentUrlFragment),
            ("https://@files.oaiusercontent.com/x#secret".into(),Detail::AttachmentUrlFragment),
            ("https://@files.oaiusercontent.com/x".into(),Detail::AttachmentUrlRawAt),
            ("https://:@files.oaiusercontent.com/x".into(),Detail::AttachmentUrlRawAt),
        ] {
            let error=target(&value).unwrap_err();
            assert_eq!(error,failed(detail));
            assert_eq!(error.to_string(),"attachment_unavailable");
        }
        for value in ["https://files.oaiusercontent.com/generated?secret=fixture",
            "https://FILES.OAIUSERCONTENT.COM:443/generated?secret=fixture",
            "https://files.oaiusercontent.com/x@fixture?secret=@fixture"] {
            assert!(target(value).is_ok());
        }
        let prefix="https://files.oaiusercontent.com/";
        assert!(target(&format!("{prefix}{}","x".repeat(4096-prefix.len()))).is_ok());
    }
    #[test]
    fn raw_at_detail_is_distinct_from_parsed_userinfo() {
        for value in ["https://files.oaiusercontent.com?secret=@fixture",
            "https://@files.oaiusercontent.com/x", "https://:@files.oaiusercontent.com/x"] {
            let parsed=url::Url::parse(value).unwrap();
            assert!(parsed.username().is_empty());
            assert!(parsed.password().is_none());
            assert_eq!(target(value).unwrap_err(),failed(Detail::AttachmentUrlRawAt));
        }
        assert_eq!(target("https://user:secret@files.oaiusercontent.com/x").unwrap_err(),
            failed(Detail::AttachmentUrlUserinfo));
        assert_eq!(target("https://files.oaiusercontent.com?secret=@fixture#fragment").unwrap_err(),
            failed(Detail::AttachmentUrlFragment));
        assert!(target("https://files.oaiusercontent.com?secret=fixture").is_ok());
        assert!(target("https://files.oaiusercontent.com/?secret=@fixture").is_ok());
    }
    #[test]
    fn every_failure_keeps_a_fixed_detail_without_input_data() {
        for (failure,detail) in [(Failure::Dns,Detail::AttachmentDns),(Failure::Address,Detail::AttachmentAddress),
            (Failure::Client,Detail::AttachmentHttpClient),(Failure::Timeout,Detail::AttachmentTimeout),
            (Failure::Request,Detail::AttachmentHttpRequest),(Failure::Busy,Detail::AttachmentHttpResponse),(Failure::Response,Detail::AttachmentHttpResponse),
            (Failure::Body,Detail::AttachmentBody)] {
            assert_eq!(refused(failure),failed(detail));
            assert_eq!(refused(failure).to_string(),"attachment_unavailable");
        }
        assert_eq!(refused(Failure::TooLarge),invalid().with_mcp_detail(Detail::AttachmentBody));
    }
}
