// SPDX-License-Identifier: MIT
//! Fixed metadata only; never format requests, errors, headers or response bodies.
//! `activity` holds the one exception, text an agent wrote for the operator.
use super::{inputs::ValidationError, ToolFailure};
use crate::error::McpDiagnosticDetail;
use axum::{http::StatusCode, response::Response};
use crate::config::LogLevel;
use std::io::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation { Unknown, Discover, Initialize, Initialized, Ping, List, Resources, ResourceTemplates, ReadResource, Search, Catalog, Create, Edit, Download, PrepareUpload, CollectionRead,
    #[cfg(meguri_native_server)] Management,
    #[cfg(meguri_native_server)] AuditCards,
    #[cfg(meguri_native_server)] SearchCards,
    #[cfg(meguri_native_server)] StoreMedia,
    #[cfg(meguri_native_server)] DownloadNotes,
    #[cfg(meguri_native_server)] SendFeedback, #[cfg(meguri_native_server)] SubmitReviews }
impl Operation {
    pub fn classify(value: &serde_json::Value) -> Self {
        match value.get("method").and_then(serde_json::Value::as_str) {
            Some("server/discover") => Self::Discover,
            Some("initialize") => Self::Initialize,
            Some("notifications/initialized") => Self::Initialized,
            Some("ping") => Self::Ping,
            Some("tools/list") => Self::List,
            Some("resources/list") => Self::Resources,
            Some("resources/templates/list") => Self::ResourceTemplates,
            Some("resources/read") => Self::ReadResource,
            Some("tools/call") => match value["params"]["name"].as_str() {
                Some("search_notes") => Self::Search,
                Some("list_decks_and_note_types") => Self::Catalog,
                Some("create_note") => Self::Create,
                Some("edit_note") => Self::Edit,
                Some("download_collection") => Self::Download,
                Some("prepare_media_upload") => Self::PrepareUpload,
                #[cfg(meguri_native_server)]
                Some("store_media") => Self::StoreMedia,
                #[cfg(meguri_native_server)]
                Some("audit_cards") => Self::AuditCards,
                #[cfg(meguri_native_server)]
                Some("search_cards") => Self::SearchCards,
                #[cfg(meguri_native_server)]
                Some("download_notes") => Self::DownloadNotes,
                #[cfg(meguri_native_server)]
                Some("send_feedback") => Self::SendFeedback,
                #[cfg(meguri_native_server)]
                Some("submit_reviews") => Self::SubmitReviews,
                #[cfg(meguri_native_server)]
                Some(name) if crate::collection::mcp::management::known(name) => Self::Management,
                Some(name) if super::descriptors::access(name) == Some(super::descriptors::Access::Read) => Self::CollectionRead,
                _ => Self::Unknown,
            },
            _ => Self::Unknown,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown", Self::Discover => "discover", Self::Initialize => "initialize",
            Self::Initialized => "initialized", Self::Ping => "ping", Self::List => "tools_list",
            Self::Resources => "resources_list", Self::ResourceTemplates => "resource_templates_list",
            Self::ReadResource => "resource_read",
            Self::Search => "search_notes", Self::Catalog => "list_decks_and_note_types",
            Self::Create => "create_note", Self::Edit => "edit_note", Self::Download => "download_collection",
            Self::PrepareUpload => "prepare_media_upload",
            #[cfg(meguri_native_server)]
            Self::StoreMedia => "store_media",
            Self::CollectionRead => "collection_read",
            #[cfg(meguri_native_server)]
            Self::Management => "collection_management",
            #[cfg(meguri_native_server)]
            Self::AuditCards => "audit_cards",
            #[cfg(meguri_native_server)]
            Self::SearchCards => "search_cards",
            #[cfg(meguri_native_server)]
            Self::DownloadNotes => "download_notes",
            #[cfg(meguri_native_server)]
            Self::SendFeedback => "send_feedback",
            #[cfg(meguri_native_server)]
            Self::SubmitReviews => "submit_reviews",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransportFailure { Origin, Method, ContentType, Shutdown, Busy, BodyLimit, BodyRead, BodyTimeout }
impl TransportFailure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Origin => "origin_rejected", Self::Method => "method_rejected",
            Self::ContentType => "content_type", Self::Shutdown => "shutdown",
            Self::Busy => "admission_busy", Self::BodyLimit => "body_limit",
            Self::BodyRead => "body_read", Self::BodyTimeout => "body_timeout",
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Origin => "Use the configured server origin.", Self::Method => "Use POST for MCP requests.",
            Self::ContentType => "Send an application/json request body.",
            Self::Shutdown => "The server is shutting down. Reconnect when it is available.",
            Self::Busy => "The server is busy. Retry after one second.",
            Self::BodyLimit => "Reduce the request body to at most 1 MiB.",
            Self::BodyRead => "Send a complete JSON request body.",
            Self::BodyTimeout => "Send the complete request body within ten seconds.",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage { Transport, Protocol, Authorization, Dispatch, Response }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Success, Transport(TransportFailure), InvalidParameters(ValidationError),
    Protocol(ValidationError), ToolError(ToolFailure), Challenge, StepUp, Internal,
}
/// Progress uses the existing fixed detail slot, never a numeric log field.
#[derive(Clone, Copy)]
enum ScanProgress { Zero, UnderThousand, UnderTenThousand, TenThousandPlus }
impl ScanProgress {
    fn observed(examined: u64) -> Self {
        match examined {
            0 => Self::Zero, 1..=999 => Self::UnderThousand,
            1_000..=9_999 => Self::UnderTenThousand, _ => Self::TenThousandPlus,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Zero => "scan_0", Self::UnderThousand => "scan_1_to_999",
            Self::UnderTenThousand => "scan_1000_to_9999", Self::TenThousandPlus => "scan_10000_plus",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Diagnostic { pub stage: Stage, pub operation: Operation, pub outcome: Outcome, pub detail: Option<McpDiagnosticDetail> }
impl Diagnostic {
    pub fn new(stage: Stage, outcome: Outcome) -> Self { Self { stage, operation:Operation::Unknown, outcome, detail:None } }
    pub fn with_detail(mut self, detail: Option<McpDiagnosticDetail>) -> Self {
        self.detail = detail;
        self
    }
    pub fn attach(self, mut response: Response) -> Response {
        response.extensions_mut().insert(self);
        response
    }
    /// The fixed outcome and reason labels shared by every record.
    pub fn labels(self) -> (&'static str, &'static str) {
        match self.outcome {
            Outcome::Success => ("success", "none"),
            Outcome::Transport(v) => ("rejected", v.reason()),
            Outcome::InvalidParameters(v) => ("invalid_parameters", v.reason()),
            Outcome::Protocol(v) => ("rejected", v.reason()),
            Outcome::ToolError(v) => ("tool_error", v.reason()),
            Outcome::Challenge => ("challenge", "authorization_required"),
            Outcome::StepUp => ("step_up", "additional_scope_required"),
            Outcome::Internal => ("failure", "internal_error"),
        }
    }
    pub fn record(self, level: LogLevel, status: StatusCode, elapsed_ms: u128) -> Option<String> {
        if level == LogLevel::Off || (level == LogLevel::Info && self.outcome == Outcome::Success) { return None; }
        let stage = match self.stage { Stage::Transport => "transport", Stage::Protocol => "protocol",
            Stage::Authorization => "authorization", Stage::Dispatch => "dispatch", Stage::Response => "response" };
        let (outcome, reason) = self.labels();
        let mut record = format!("mcp_response_ready stage={stage} operation={} status={} outcome={outcome} reason={reason}",
            self.operation.label(), status.as_u16());
        let detail = self.detail.map(McpDiagnosticDetail::label).or_else(|| match self.outcome {
            Outcome::ToolError(failure) => failure.examined_count().map(|n| ScanProgress::observed(n).label()),
            _ => None,
        });
        if let Some(detail) = detail { record.push_str(&format!(" detail={detail}")); }
        if level == LogLevel::Debug { record.push_str(&format!(" elapsed_ms={elapsed_ms}")); }
        Some(record)
    }
    pub fn emit(self, level: LogLevel, status: StatusCode, elapsed_ms: u128) {
        if let Some(record) = self.record(level, status, elapsed_ms) {
            let _ = writeln!(std::io::stderr().lock(), "{record}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_read_registry_classifies_fixed_labels_without_private_input() {
        for (name,_,_) in crate::collection::mcp::Backend::read_descriptors() {
            let request=json!({"method":"tools/call","id":"generated-private-id",
                "params":{"name":name,"arguments":{"generated-private-argument":"generated-private-content"}}});
            let operation=Operation::classify(&request);
            let label = match name {
                "search_notes" => "search_notes",
                #[cfg(meguri_native_server)]
                "search_cards" => "search_cards",
                #[cfg(meguri_native_server)]
                "audit_cards" => "audit_cards",
                _ => "collection_read",
            };
            assert_eq!(operation.label(), label, "{name}");
            let record=Diagnostic {stage:Stage::Protocol,operation,
                outcome:Outcome::InvalidParameters(ValidationError::Arguments),detail:None}
                .record(LogLevel::Debug,StatusCode::OK,7).unwrap();
            let expected=format!("mcp_response_ready stage=protocol operation={label} status=200 outcome=invalid_parameters reason=invalid_arguments elapsed_ms=7");
            assert_eq!(record,expected);
        }
        for name in ["generated-private-tool", "search_cards_generated_private", "audit_cards\noperation=generated-private", "download_notes_generated_private"] {
            let request=json!({"method":"tools/call","params":{"name":name,
                "arguments":{"generated-private-argument":"generated-private-content"}}});
            let operation=Operation::classify(&request);
            assert_eq!(operation,Operation::Unknown);
            let record=Diagnostic {stage:Stage::Protocol,operation,
                outcome:Outcome::InvalidParameters(ValidationError::Arguments),detail:None}
                .record(LogLevel::Debug,StatusCode::OK,7).unwrap();
            assert!(record.contains("operation=unknown "));assert!(!record.contains("generated-private"));
        }
    }

    #[test]
    fn legacy_and_management_diagnostic_labels_remain_fixed() {
        for (name,label) in [("search_notes","search_notes"),("list_decks_and_note_types","list_decks_and_note_types"),
            ("create_note","create_note"),("edit_note","edit_note"),("download_collection","download_collection"),
            ("prepare_media_upload","prepare_media_upload")] {
            assert_eq!(Operation::classify(&json!({"method":"tools/call","params":{"name":name}})).label(),label);
        }
        #[cfg(meguri_native_server)]
        for (name,_,_) in crate::collection::mcp::management::descriptors() {
            assert_eq!(Operation::classify(&json!({"method":"tools/call","params":{"name":name}})),Operation::Management);
        }
    }

    #[test]
    #[cfg(meguri_native_server)]
    fn native_scan_logs_use_fixed_operation_reasons_and_coarse_progress_only() {
        for name in ["audit_cards", "search_cards", "search_notes", "download_notes"] {
            let operation = Operation::classify(&json!({"method":"tools/call","id":"generated-private-id",
                "params":{"name":name,"arguments":{"query":"generated-private-query","deck_id":"987654321"},
                    "_meta":{"generated-private-key":"generated-private-value"}}}));
            assert_eq!(operation.label(), name);
            for (unit, reason) in [
                ("working_set_bytes", "limit_memory"), ("scan_bytes", "limit_cumulative_scan"),
                ("result_bytes", "limit_response_size"), ("milliseconds", "limit_deadline"),
                ("sqlite_instructions", "limit_sqlite_work"), ("candidates", "limit_candidate_count"),
            ] {
                for (examined, detail) in [
                    (None, ""), (Some(0), " detail=scan_0"),
                    (Some(1), " detail=scan_1_to_999"), (Some(999), " detail=scan_1_to_999"),
                    (Some(1_000), " detail=scan_1000_to_9999"), (Some(9_999), " detail=scan_1000_to_9999"),
                    (Some(10_000), " detail=scan_10000_plus"), (Some(54_321), " detail=scan_10000_plus"),
                    (Some(u64::MAX), " detail=scan_10000_plus"),
                ] {
                    let failure = ToolFailure::MeasuredTooLarge { actual: 654_321, limit: 123_456, unit }
                        .with_examined_count(examined);
                    let diagnostic = Diagnostic { stage: Stage::Dispatch, operation, outcome: Outcome::ToolError(failure), detail: None };
                    let expected = format!("mcp_response_ready stage=dispatch operation={name} status=200 outcome=tool_error reason={reason}{detail}");
                    assert_eq!(diagnostic.record(LogLevel::Info, StatusCode::OK, 17).unwrap(), expected);
                    assert_eq!(diagnostic.record(LogLevel::Debug, StatusCode::OK, 17).unwrap(), format!("{expected} elapsed_ms=17"));
                    assert!(diagnostic.record(LogLevel::Off, StatusCode::OK, 17).is_none());
                }
            }
        }
    }

    #[test]
    fn limit_logs_sanitize_units_and_preserve_explicit_phase_details() {
        let failure = ToolFailure::MeasuredTooLarge { actual: 654_321, limit: 123_456,
            unit: "generated-private-unit\nreason=generated-private-value" }.with_examined_count(Some(54_321));
        let diagnostic = Diagnostic::new(Stage::Dispatch, Outcome::ToolError(failure));
        assert_eq!(diagnostic.record(LogLevel::Debug, StatusCode::OK, 17).unwrap(),
            "mcp_response_ready stage=dispatch operation=unknown status=200 outcome=tool_error reason=result_too_large detail=scan_10000_plus elapsed_ms=17");
        let phase = diagnostic.with_detail(Some(McpDiagnosticDetail::CollectionAccess));
        assert_eq!(phase.record(LogLevel::Info, StatusCode::OK, 17).unwrap(),
            "mcp_response_ready stage=dispatch operation=unknown status=200 outcome=tool_error reason=result_too_large detail=collection_access");
        let unmeasured = Diagnostic::new(Stage::Dispatch,
            Outcome::ToolError(ToolFailure::ResultTooLarge.with_examined_count(Some(0))));
        assert_eq!(unmeasured.record(LogLevel::Info, StatusCode::OK, 17).unwrap(),
            "mcp_response_ready stage=dispatch operation=unknown status=200 outcome=tool_error reason=result_too_large detail=scan_0");
        let unobserved = Diagnostic::new(Stage::Dispatch, Outcome::ToolError(ToolFailure::ResultTooLarge));
        assert_eq!(unobserved.record(LogLevel::Info, StatusCode::OK, 17).unwrap(),
            "mcp_response_ready stage=dispatch operation=unknown status=200 outcome=tool_error reason=result_too_large");
    }
}
