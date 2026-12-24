// SPDX-License-Identifier: MIT
//! U1 protocol engine. The host transports bytes and owns durable block I/O;
//! only Rust interprets wire JSON, credentials, collection and media state.
#![allow(dead_code)]
#[cfg(all(feature = "runtime-diagnostics", not(debug_assertions)))]
compile_error!("runtime-diagnostics requires the local diagnostic profile");
mod authority;
mod data;
#[cfg(all(feature = "runtime-diagnostics", target_arch = "wasm32"))]
mod diagnostics;
#[cfg(not(target_arch = "wasm32"))]
mod native_harness;
mod oauth;
mod operator;
#[path = "../../src/passkey.rs"]
mod passkey;
mod service;
mod signature;
mod web;
#[cfg(not(target_arch = "wasm32"))]
use native_harness::{crypto, error, storage};
#[cfg(target_arch = "wasm32")]
mod abi;
#[path = "../../src/protocol/codec.rs"]
mod codec;
pub mod collection;
#[path = "../../src/credential.rs"]
mod credential;
mod engine;
mod files;
#[path = "../../src/protocol/login.rs"]
mod login;
#[path = "../../src/mcp_dates.rs"]
mod mcp_dates;
mod media;
#[path = "../../src/protocol/meta.rs"]
mod meta;
mod normal;
#[cfg(target_arch = "wasm32")]
mod vfs;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, Clone, Copy)]
pub struct Error {
    pub code: &'static str,
    pub field: Option<&'static str>,
    pub retry_after: Option<u64>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) mcp_detail: Option<error::McpDiagnosticDetail>,
}
impl Error {
    pub const fn new(code: &'static str) -> Self {
        Self {
            code,
            field: None,
            retry_after: None,
            #[cfg(not(target_arch = "wasm32"))]
            mcp_detail: None,
        }
    }
    pub const fn field(field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..Self::new("validation_failed")
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_mcp_detail(mut self, detail: error::McpDiagnosticDetail) -> Self {
        self.mcp_detail = Some(detail);
        self
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn mcp_storage_detail(mut self, detail: error::McpDiagnosticDetail) -> Self {
        if self.code == "storage_unavailable" && self.mcp_detail.is_none() {
            self.mcp_detail = Some(detail);
        }
        self
    }
    pub fn status(&self) -> u16 {
        match self.code {
            "authentication_failed" | "stale_authority" | "capability_invalid" => 403,
            "invalid_request"
            | "invalid_collection"
            | "validation_failed"
            | "unsupported_normal_case" => 400,
            "invalid_session" | "missing_media" | "claim_in_progress" | "busy" => 409,
            "request_too_large" => 413,
            "rate_limited" => 429,
            "storage_unavailable" | "admission_closed" | "storage_version" => 503,
            "route_not_found" => 404,
            _ => 500,
        }
    }
}
impl From<rusqlite::Error> for Error {
    #[cfg_attr(feature = "runtime-diagnostics", track_caller)]
    fn from(error: rusqlite::Error) -> Self {
        #[cfg(all(feature = "runtime-diagnostics", target_arch = "wasm32"))]
        crate::diagnostics::sqlite(&error);
        let _ = error;
        Self::new("storage_unavailable")
    }
}
impl From<std::io::Error> for Error {
    #[cfg_attr(feature = "runtime-diagnostics", track_caller)]
    fn from(error: std::io::Error) -> Self {
        #[cfg(all(feature = "runtime-diagnostics", target_arch = "wasm32"))]
        crate::diagnostics::io(&error);
        let _ = error;
        Self::new("storage_unavailable")
    }
}
impl From<serde_json::Error> for Error {
    #[cfg_attr(feature = "runtime-diagnostics", track_caller)]
    fn from(error: serde_json::Error) -> Self {
        #[cfg(all(feature = "runtime-diagnostics", target_arch = "wasm32"))]
        crate::diagnostics::json(&error);
        let _ = error;
        Self::new("invalid_request")
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}
impl std::error::Error for Error {}

pub(crate) const JSON_LIMIT: u64 = 2 * 1024 * 1024;
pub(crate) const WIRE_LIMIT: u64 = 32 * 1024 * 1024;
pub(crate) const COLLECTION_LIMIT: u64 = 64 * 1024 * 1024;
pub(crate) const MEDIA_LIMIT: u64 = 32 * 1024 * 1024;
pub(crate) const FILE_LIMIT: u64 = 8 * 1024 * 1024;
pub(crate) const LEASE_MS: i64 = 120_000;
pub(crate) fn timestamp(now: i64) -> Result<String> {
    time::OffsetDateTime::from_unix_timestamp(now / 1000)
        .map_err(|_| Error::new("storage_unavailable"))?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| Error::new("storage_unavailable"))
}
pub(crate) fn invalid() -> Error {
    Error::new("invalid_request")
}

#[cfg(test)]
mod tests;
