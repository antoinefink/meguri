// SPDX-License-Identifier: MIT
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub code: &'static str,
    pub field: Option<&'static str>,
    pub retry_after: Option<u64>,
    pub(crate) mcp_detail: Option<McpDiagnosticDetail>,
    pub(crate) mcp_size: Option<(u64,u64,&'static str)>,
    pub(crate) mcp_progress: Option<u64>,
}
impl Error {
    pub const fn new(code: &'static str) -> Self {
        Self {
            code,
            field: None,
            retry_after: None,
            mcp_detail: None,
            mcp_size: None,
            mcp_progress: None,
        }
    }
    pub const fn field(field: &'static str) -> Self {
        Self {
            code: "validation_failed",
            field: Some(field),
            retry_after: None,
            mcp_detail: None,
            mcp_size: None,
            mcp_progress: None,
        }
    }
    pub fn limited(seconds: u64) -> Self {
        Self {
            code: "rate_limited",
            field: None,
            retry_after: Some(seconds.max(1)),
            mcp_detail: None,
            mcp_size: None,
            mcp_progress: None,
        }
    }
    pub(crate) fn with_mcp_detail(mut self, detail: McpDiagnosticDetail) -> Self {
        self.mcp_detail = Some(detail);
        self
    }
    /// An erased storage cause permits a phase label, never a guessed cause.
    pub(crate) fn mcp_storage_detail(mut self, detail: McpDiagnosticDetail) -> Self {
        if self.code == "storage_unavailable" && self.mcp_detail.is_none() {
            self.mcp_detail = Some(detail);
        }
        self
    }
    pub(crate) fn too_large(actual:u64,limit:u64,unit:&'static str)->Self {
        let mut e=Self::new("result_too_large");e.mcp_size=Some((actual,limit,unit));e
    }
    /// Observed progress only; this is never a matching or total row count.
    pub(crate) fn with_mcp_progress(mut self, examined: u64) -> Self {
        if self.code == "result_too_large" {
            self.mcp_progress = Some(examined);
        }
        self
    }
    pub fn status(&self) -> StatusCode {
        match self.code {
            "authentication_failed" => StatusCode::UNAUTHORIZED,
            "permission_denied" | "origin_rejected" | "capability_invalid" | "verification_required" | "proof_rejected" => StatusCode::FORBIDDEN,
            "username_unavailable"
            | "claim_in_progress"
            | "sole_administrator"
            | "passkey_exists"
            | "passkey_limit"
            | "api_key_limit"
            | "last_sign_in_method"
            | "password_exists"
            | "stale_authority" | "backup_storage_permanent" => StatusCode::CONFLICT,
            "validation_failed" | "passkey_invalid" => StatusCode::UNPROCESSABLE_ENTITY,
            "rate_limited" | "upload_capacity" => StatusCode::TOO_MANY_REQUESTS,
            "backup_storage_unavailable" | "provision_unavailable" | "storage_unavailable" | "admission_closed" => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            "attachment_invalid" | "attachment_unavailable" => StatusCode::BAD_REQUEST,
            "browse_conflict" | "attachment_conflict" | "busy" => StatusCode::CONFLICT,
            "invalid_request" => StatusCode::BAD_REQUEST,
            "unsupported_content_type" => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "request_too_large" => StatusCode::PAYLOAD_TOO_LARGE,
            "route_not_found" | "not_found" => StatusCode::NOT_FOUND,
            "study_unavailable" | "fsrs_prepare_failed" | "clock_inconsistent" => StatusCode::SERVICE_UNAVAILABLE,
            "collection_busy" | "session_gone" | "generation_changed" | "undo_unavailable"
                | "note_conflict" | "fsrs_policy_pending" | "preset_unsupported" => StatusCode::CONFLICT,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}
impl From<rusqlite::Error> for Error {
    fn from(_: rusqlite::Error) -> Self {
        Self::new("storage_unavailable")
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::new("storage_unavailable")
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}
impl std::error::Error for Error {}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct Detail {
            code: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            field: Option<&'static str>,
        }
        #[derive(Serialize)]
        struct Body {
            error: Detail,
        }
        let mut response = crate::response::json(
            self.status(),
            Body {
                error: Detail {
                    code: self.code,
                    field: self.field,
                },
            },
        );
        if let Some(seconds) = self.retry_after {
            response.headers_mut().insert(
                "retry-after",
                seconds.to_string().parse().expect("integer header"),
            );
        }
        response
    }
}

/// MCP terminal diagnostics only. Never serialize into a client error body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpDiagnosticDetail {
    McpQueue, PublicationGate, NativeWriter, CollectionPath, CollectionPin,
    CollectionStorage, CollectionWorker, AuthorityStorage, CollectionOpen,
    CollectionAccess, SqliteOpen, SqliteOpenBusy, SqliteAccess, SqliteAccessBusy,
    AttachmentClient, AttachmentUrlLength, AttachmentUrlCharacters, AttachmentUrlParse,
    AttachmentUrlScheme, AttachmentUrlHost, AttachmentUrlPort, AttachmentUrlUserinfo,
    AttachmentUrlFragment, AttachmentUrlRawAt, AttachmentDns, AttachmentAddress,
    AttachmentHttpClient, AttachmentHttpRequest, AttachmentHttpResponse,
    AttachmentTimeout, AttachmentBody,
}
impl McpDiagnosticDetail {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::McpQueue => "mcp_queue",
            Self::PublicationGate => "publication_gate", Self::NativeWriter => "native_writer",
            Self::CollectionPath => "collection_path", Self::CollectionPin => "collection_pin",
            Self::CollectionStorage => "collection_storage", Self::CollectionWorker => "collection_worker",
            Self::AuthorityStorage => "authority_storage", Self::CollectionOpen => "collection_open",
            Self::CollectionAccess => "collection_access", Self::SqliteOpen => "sqlite_open",
            Self::SqliteOpenBusy => "sqlite_open_busy", Self::SqliteAccess => "sqlite_access",
            Self::SqliteAccessBusy => "sqlite_access_busy",
            Self::AttachmentClient => "attachment_client",
            Self::AttachmentUrlLength => "attachment_url_length",
            Self::AttachmentUrlCharacters => "attachment_url_characters",
            Self::AttachmentUrlParse => "attachment_url_parse",
            Self::AttachmentUrlScheme => "attachment_url_scheme",
            Self::AttachmentUrlHost => "attachment_url_host",
            Self::AttachmentUrlPort => "attachment_url_port",
            Self::AttachmentUrlUserinfo => "attachment_url_userinfo",
            Self::AttachmentUrlFragment => "attachment_url_fragment",
            Self::AttachmentUrlRawAt => "attachment_url_raw_at",
            Self::AttachmentDns => "attachment_dns", Self::AttachmentAddress => "attachment_address",
            Self::AttachmentHttpClient => "attachment_http_client",
            Self::AttachmentHttpRequest => "attachment_http_request",
            Self::AttachmentHttpResponse => "attachment_http_response",
            Self::AttachmentTimeout => "attachment_timeout", Self::AttachmentBody => "attachment_body",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn study_clock_inconsistent_returns_service_unavailable() {
        let error = Error::new("clock_inconsistent");
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(error.into_response().status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn upload_capacity_is_distinct_from_collection_busy() {
        assert_eq!(Error::new("upload_capacity").status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(Error::new("busy").status(), StatusCode::CONFLICT);
    }

    #[test]
    fn progress_is_optional_observed_metadata_only_for_limit_errors() {
        for error in [Error::new("busy"), Error::field("generated"), Error::limited(0),
            Error::from(std::io::Error::other("generated private cause")),
            Error::from(rusqlite::Error::InvalidQuery)] {
            assert_eq!(error.mcp_progress, None);
            assert_eq!(error.clone().with_mcp_progress(0), error);
            assert_eq!(error.clone().with_mcp_progress(12_345), error);
        }
        let error = Error::too_large(2, 1, "scan_bytes");
        assert_eq!(error.mcp_progress, None);
        let error = error.with_mcp_progress(0);
        assert_eq!(error.mcp_size, Some((2, 1, "scan_bytes")));
        assert_eq!(error.mcp_progress, Some(0));
        assert_eq!(error.to_string(), "result_too_large");
        assert_eq!(error.with_mcp_progress(12_345).mcp_progress, Some(12_345));
        assert_eq!(Error::new("result_too_large").with_mcp_progress(0).mcp_progress, Some(0));
    }
}
