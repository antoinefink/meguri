// SPDX-License-Identifier: MIT
use crate::{Error, Result};
use std::{
    collections::HashSet,
    net::{IpAddr, SocketAddr},
    num::NonZeroU64,
};
use url::Url;
pub(crate) mod operator_clients;
pub(crate) use operator_clients::OperatorClient;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum LogLevel {
    #[default]
    Off,
    Info,
    Debug,
}
impl LogLevel {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "off" => Ok(Self::Off),
            "info" => Ok(Self::Info),
            "debug" => Ok(Self::Debug),
            _ => Err(Error::field("log_level")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClientIpHeader {
    #[default]
    XForwardedFor,
    CfConnectingIp,
}
impl ClientIpHeader {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "x-forwarded-for" => Ok(Self::XForwardedFor),
            "cf-connecting-ip" => Ok(Self::CfConnectingIp),
            _ => Err(Error::field("client_ip_header")),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::XForwardedFor => "x-forwarded-for",
            Self::CfConnectingIp => "cf-connecting-ip",
        }
    }
}

#[derive(Clone)]
pub struct Config {
    origin: String,
    pub listen: SocketAddr,
    pub trusted_peers: HashSet<IpAddr>,
    // Cloudflare sets one CF-Connecting-IP on every request, but only appends
    // to X-Forwarded-For when the client sent it.
    pub client_ip_header: ClientIpHeader,
    pub temp_bytes: NonZeroU64,
    pub native_compressed_bytes: NonZeroU64,
    pub native_decompressed_bytes: NonZeroU64,
    pub log_level: LogLevel,
    /// Let clients that nobody registered identify themselves (M19).
    pub unknown_clients: bool,
    operator_clients: Vec<OperatorClient>,
}
impl Config {
    pub fn new(origin: &str, listen: SocketAddr) -> Result<Self> {
        let parsed = Url::parse(origin).map_err(|_| Error::field("public_origin"))?;
        let serialized = parsed.origin().ascii_serialization();
        // Require the exact serialized origin. This also excludes implicit
        // normalization, trailing slash, empty userinfo, default-port aliases.
        if parsed.scheme() != "https"
            || parsed.host_str().is_none()
            || parsed.username() != ""
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || parsed.path() != "/"
            || serialized != origin
        {
            return Err(Error::field("public_origin"));
        }
        Ok(Self {
            origin: serialized,
            listen,
            trusted_peers: HashSet::new(),
            client_ip_header: ClientIpHeader::default(),
            temp_bytes: NonZeroU64::new(2 * 1024 * 1024 * 1024).unwrap(),
            native_compressed_bytes: NonZeroU64::new(104_857_600).unwrap(),
            native_decompressed_bytes: NonZeroU64::new(314_572_800).unwrap(),
            log_level: LogLevel::Off,
            unknown_clients: true,
            operator_clients: Vec::new(),
        })
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    /// Explicit operator-reviewed startup configuration, never protocol input.
    pub fn with_operator_clients(mut self, json: &str) -> Result<Self> {
        self.operator_clients = operator_clients::parse(json)?;
        Ok(self)
    }
    pub(crate) fn operator_clients(&self) -> &[OperatorClient] {
        &self.operator_clients
    }
    pub fn parse_unknown_clients(value: &str) -> Result<bool> {
        match value {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(Error::field("mcp_unknown_clients")),
        }
    }
    pub fn server_url(&self) -> String {
        format!("{}/", self.origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_clients_are_on_unless_switched_off_by_the_exact_word() {
        assert!(Config::new("https://sync.example.test","127.0.0.1:0".parse().unwrap()).unwrap().unknown_clients);
        assert_eq!((Config::parse_unknown_clients("on"),Config::parse_unknown_clients("off")),(Ok(true),Ok(false)));
        for value in ["","OFF","0","false","no"," off"] {
            assert_eq!(Config::parse_unknown_clients(value),Err(Error::field("mcp_unknown_clients")));
        }
    }
}
