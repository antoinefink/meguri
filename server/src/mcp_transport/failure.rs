// SPDX-License-Identifier: MIT
use super::descriptors::Access;
/// Fixed public outcomes prevent SQL, collection text or bearer material from
/// entering protocol errors. Write busy certifies that no write committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolFailure {
    NotFound,
    NoMatchingCards,
    Conflict,
    CollectionRevisionConflict,
    InvalidInput,
    ResultTooLarge,
    MeasuredTooLarge { actual:u64,limit:u64,unit:&'static str },
    ResultTooLargeWithProgress { examined_count: u64 },
    MeasuredTooLargeWithProgress { actual: u64, limit: u64, unit: &'static str, examined_count: u64 },
    UnsupportedCollection,
    Busy,
    #[cfg(meguri_native_server)]
    SafetyUnavailable,
    #[cfg(meguri_native_server)]
    UploadCapacity,
    #[cfg(meguri_native_server)]
    ReviewCapacity,
    AttachmentInvalid,
    AttachmentUnavailable,
    AttachmentConflict,
    Internal,
}
impl ToolFailure {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found", Self::NoMatchingCards => "no_matching_cards", Self::Conflict | Self::CollectionRevisionConflict => "conflict",
            Self::InvalidInput => "invalid_input",
            Self::ResultTooLarge | Self::MeasuredTooLarge {..}
                | Self::ResultTooLargeWithProgress {..} | Self::MeasuredTooLargeWithProgress {..} => "result_too_large",
            Self::UnsupportedCollection => "unsupported_collection", Self::Busy => "busy",
            #[cfg(meguri_native_server)]
            Self::SafetyUnavailable => "safety_unavailable",
            #[cfg(meguri_native_server)]
            Self::UploadCapacity => "upload_capacity",
            #[cfg(meguri_native_server)]
            Self::ReviewCapacity => "review_capacity",
            Self::AttachmentInvalid => "attachment_invalid", Self::AttachmentUnavailable => "attachment_unavailable",
            Self::AttachmentConflict => "attachment_conflict", Self::Internal => "internal_error",
        }
    }
    pub(crate) fn with_examined_count(self, examined: Option<u64>) -> Self {
        let Some(examined_count) = examined else { return self; };
        match self {
            Self::ResultTooLarge | Self::ResultTooLargeWithProgress {..} => Self::ResultTooLargeWithProgress { examined_count },
            Self::MeasuredTooLarge { actual, limit, unit }
                | Self::MeasuredTooLargeWithProgress { actual, limit, unit, .. } =>
                Self::MeasuredTooLargeWithProgress { actual, limit, unit, examined_count },
            _ => self,
        }
    }
    pub(super) fn examined_count(self) -> Option<u64> {
        match self {
            Self::ResultTooLargeWithProgress { examined_count }
                | Self::MeasuredTooLargeWithProgress { examined_count, .. } => Some(examined_count),
            _ => None,
        }
    }
    fn measurement(self) -> Option<(u64, u64, &'static str)> {
        match self {
            Self::MeasuredTooLarge { actual, limit, unit }
                | Self::MeasuredTooLargeWithProgress { actual, limit, unit, .. } => Some((actual, limit, unit)),
            _ => None,
        }
    }
    /// Only fixed categories reach terminal logs, never the measurement or unit.
    pub(super) fn reason(self) -> &'static str {
        self.measurement().and_then(|(_, _, unit)| LimitKind::from_unit(unit))
            .map_or_else(|| self.code(), LimitKind::reason)
    }
    pub(super) fn value_for_access(self, access: Access) -> serde_json::Value {
        if self == Self::Busy && access == Access::Read {
            serde_json::json!({"error":{"code":"busy",
                "message":"The collection is busy. Try again after one second.",
                "retryable":true,"retry_after_ms":1000}})
        } else { self.value() }
    }
    pub(super) fn value(self) -> serde_json::Value {
        let code = self.code();
        let message = match self {
            Self::NoMatchingCards => "No eligible cards matched. The previous filtered deck definition and members are preserved. Change the search or explicitly allow an empty result.",
            Self::NotFound => "The note was not found. Search for the note again before editing.",
            Self::Conflict => "The note, layout or collection changed. Restart the search or list, or fetch the current note before editing.",
            Self::CollectionRevisionConflict => "expected_revision does not match the current collection revision. Use the collection token from a fresh management preview's expected_revision, not an object revision such as note type readback.revision. Or omit expected_revision and preview again to capture the current collection revision. Inspect the new preview before apply_changes; stale plans are still rejected.",
            Self::InvalidInput => "Check the tool arguments against the published schema and fetch current IDs or revisions when needed.",
            Self::ResultTooLarge | Self::MeasuredTooLarge {..}
                | Self::ResultTooLargeWithProgress {..} | Self::MeasuredTooLargeWithProgress {..} =>
                "The operation exceeds a tool limit. Narrow the selection or reduce the content processed, including oversized individual items.",
            Self::UnsupportedCollection => "This collection is not supported for this operation. Use a supported collection.",
            Self::Busy => "The collection is busy. The write did not commit. Retry after one second.",
            #[cfg(meguri_native_server)]
            Self::SafetyUnavailable => "The required safety backup could not be captured or retained. The change was not applied. Ask the server operator to check backup storage space and permissions, or wait for retained backups to expire if capacity is full, then retry the preview.",
            #[cfg(meguri_native_server)]
            Self::UploadCapacity => "The staged-upload slot quota is full (2048 per account, 4096 globally). Finish store_media for uploaded batches to release their slots, request smaller batches, or wait ten minutes for outstanding uploads to expire. This is separate from collection busy; notes were not changed.",
            #[cfg(meguri_native_server)]
            Self::ReviewCapacity => "This account already has as many recorded reviews as the server remembers in 30 days (100,000). No review of this call was saved. Send the new ones again later.",
            #[cfg(meguri_native_server)]
            Self::AttachmentInvalid => "Use a supported image, audio file or PDF within 8 MiB per file. Note attachments allow 16 MiB per call; store_media uses up to 256 MiB of global staging. SVG is unsupported; convert it to PNG first. Notes were not changed.",
            #[cfg(not(meguri_native_server))]
            Self::AttachmentInvalid => "Use a supported image, audio file or PDF within 8 MiB per file and 16 MiB per call. The note was not changed.",
            #[cfg(meguri_native_server)]
            Self::AttachmentUnavailable => "The attachment is unavailable. Use files + file_fields first where supported, only for eligible ChatGPT-provided files.oaiusercontent.com files, never public URLs. For local bytes or unavailable direct transfer, call prepare_media_upload (count 1..100 for a batch), POST local bytes to upload_url with exactly one Authorization: Bearer upload_id header and Content-Type: application/octet-stream (8 MiB each, at most four concurrent POSTs, 256 MiB global staging), then call store_media for filenames to use in import_notes, or create_note or edit_note with uploads before expires_at (ten minutes). Keep upload IDs out of URLs and chat. SVG is unsupported; convert to PNG first. No browser, sign-in or user action is needed. Notes were not changed.",
            #[cfg(not(meguri_native_server))]
            Self::AttachmentUnavailable => "The attachment is unavailable. Use files + file_fields first where supported. If direct transfer is unavailable, call prepare_media_upload for each file, POST its local bytes to upload_url with exactly one Authorization: Bearer upload_id header and Content-Type: application/octet-stream, then create_note or edit_note with uploads before expires_at. Keep upload_id out of URLs and chat. No browser, sign-in or user action is needed. The note was not changed.",
            Self::AttachmentConflict => "The media state changed or its saved name is occupied. The note was not changed. Check the collection before trying again.",
            Self::Internal => "The operation could not be completed. Check the current collection state before deciding whether to try again.",
        };
        let mut value = if let Some((actual, limit, unit)) = self.measurement() {
            let kind = LimitKind::from_unit(unit);
            serde_json::json!({"error":{"code":code,"message":kind.map_or(message, LimitKind::message),
                "limit_kind":kind.map_or("unspecified", LimitKind::label),
                "actual":actual,"limit":limit,"unit":public_unit(unit)}})
        } else if matches!(self, Self::Busy) {
            serde_json::json!({"error":{"code":code, "message":message, "retryable":true, "retry_after_ms":1000,
                "write_committed":false}})
        } else { serde_json::json!({"error":{"code":code, "message":message}}) };
        if let Some(examined) = self.examined_count() {
            value["error"]["examined_count"] = examined.into();
        }
        value
    }
}

#[derive(Clone, Copy)]
enum LimitKind { Memory, CumulativeScan, ResponseSize, Deadline, SqliteWork, CandidateCount }
impl LimitKind {
    fn from_unit(unit: &str) -> Option<Self> {
        Some(match unit {
            "working_set_bytes" => Self::Memory,
            "scan_bytes" => Self::CumulativeScan,
            "result_bytes" => Self::ResponseSize,
            "milliseconds" => Self::Deadline,
            "sqlite_instructions" => Self::SqliteWork,
            "candidates" => Self::CandidateCount,
            _ => return None,
        })
    }
    fn label(self) -> &'static str {
        match self {
            Self::Memory => "memory", Self::CumulativeScan => "cumulative_scan",
            Self::ResponseSize => "response_size", Self::Deadline => "deadline",
            Self::SqliteWork => "sqlite_work", Self::CandidateCount => "candidate_count",
        }
    }
    fn reason(self) -> &'static str {
        match self {
            Self::Memory => "limit_memory", Self::CumulativeScan => "limit_cumulative_scan",
            Self::ResponseSize => "limit_response_size", Self::Deadline => "limit_deadline",
            Self::SqliteWork => "limit_sqlite_work", Self::CandidateCount => "limit_candidate_count",
        }
    }
    fn message(self) -> &'static str {
        match self {
            Self::Memory => "The in-memory working set exceeds its byte budget. Narrow the selection or request fewer fields; reduce oversized per-item content.",
            Self::CumulativeScan => "The cumulative scan exceeds its byte budget. Narrow the selection using structured deck, note type or ID filters. Page size does not reduce the work needed for a complete scan.",
            Self::ResponseSize => "The response or export exceeds its byte limit. Request fewer fields or examples, or narrow the selection. Reduce projected content if a single item is oversized.",
            Self::Deadline => "The operation reached its elapsed-time deadline. Narrow the selection using structured deck, note type or ID filters, or simplify the checks. Page size does not reduce the work needed for a complete scan.",
            Self::SqliteWork => "The operation exceeds its SQLite instruction budget. Narrow the selection using structured deck, note type or ID filters, or simplify predicates. Page size does not reduce the work needed for a complete scan.",
            Self::CandidateCount => "The operation exceeds its candidate-count limit. Narrow the selection using structured deck, note type or ID filters. Page size does not reduce the work needed for a complete scan.",
        }
    }
}

/// Preserve established units while refusing arbitrary metadata as public text.
fn public_unit(unit: &'static str) -> &'static str {
    match unit {
        "working_set_bytes" | "scan_bytes" | "result_bytes" | "milliseconds"
            | "sqlite_instructions" | "candidates" | "bytes" | "rows" | "notes"
            | "cards" | "events" | "records" | "history_rows" | "groups" => unit,
        _ => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn serialized_error(failure: ToolFailure) -> Value {
        let value = failure.value();
        let result = super::super::result::tool_result(value.clone(), true);
        assert_eq!(result["isError"], true);
        assert_eq!(result["structuredContent"], value);
        assert_eq!(serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(), value);
        serde_json::from_slice::<Value>(&serde_json::to_vec(&result).unwrap()).unwrap()["structuredContent"]["error"].clone()
    }

    #[test]
    #[cfg(meguri_native_server)]
    fn safety_unavailable_has_fixed_reason_and_actionable_mirrored_error() {
        let failure=ToolFailure::SafetyUnavailable;
        assert_eq!(failure.reason(),"safety_unavailable");
        let error=serialized_error(failure);
        assert_eq!(error,json!({"code":"safety_unavailable","message":
            "The required safety backup could not be captured or retained. The change was not applied. Ask the server operator to check backup storage space and permissions, or wait for retained backups to expire if capacity is full, then retry the preview."}));
        assert_eq!(failure.with_examined_count(Some(123)),failure);
        assert_eq!(failure.value_for_access(Access::Manage),failure.value());
        let internal=serialized_error(ToolFailure::Internal);
        assert!(!internal["message"].as_str().unwrap().contains("not applied"));
    }

    #[test]
    fn measured_limits_have_distinct_actionable_errors_and_only_observed_progress() {
        for (unit, kind, reason, explanation) in [
            ("working_set_bytes", "memory", "limit_memory", "in-memory working set"),
            ("scan_bytes", "cumulative_scan", "limit_cumulative_scan", "cumulative scan"),
            ("result_bytes", "response_size", "limit_response_size", "response or export"),
            ("milliseconds", "deadline", "limit_deadline", "elapsed-time deadline"),
            ("sqlite_instructions", "sqlite_work", "limit_sqlite_work", "SQLite instruction budget"),
            ("candidates", "candidate_count", "limit_candidate_count", "candidate-count limit"),
        ] {
            for examined in [None, Some(0), Some(12_345)] {
                let failure = ToolFailure::MeasuredTooLarge { actual: 654_321, limit: 123_456, unit }
                    .with_examined_count(examined);
                assert_eq!(failure.reason(), reason);
                let error = serialized_error(failure);
                let message = error["message"].as_str().unwrap();
                assert!(message.contains(explanation));
                assert!(!message.contains("smaller page"));
                let mut expected = json!({"code":"result_too_large", "message":message,
                    "limit_kind":kind,"actual":654_321,"limit":123_456,"unit":unit});
                if let Some(examined) = examined { expected["examined_count"] = examined.into(); }
                assert_eq!(error, expected, "no inferred matching count or total for {unit}");
                assert_eq!(failure.value_for_access(Access::Read), failure.value());
            }
        }
    }

    #[test]
    fn absent_measurements_and_unrelated_failures_never_gain_inferred_metadata() {
        for examined in [None, Some(0), Some(7)] {
            let failure = ToolFailure::ResultTooLarge.with_examined_count(examined);
            let error = serialized_error(failure);
            let mut expected = json!({"code":"result_too_large","message":failure.value()["error"]["message"]});
            if let Some(examined) = examined { expected["examined_count"] = examined.into(); }
            assert_eq!(error, expected);
        }
        for failure in [ToolFailure::Busy, ToolFailure::Internal, ToolFailure::InvalidInput] {
            assert_eq!(failure.with_examined_count(Some(0)), failure);
            assert_eq!(failure.with_examined_count(Some(12_345)), failure);
            assert_eq!(failure.examined_count(), None);
        }
    }

    #[test]
    fn legacy_measurements_preserve_units_without_guessing_a_limit_kind() {
        for unit in ["bytes", "rows", "notes", "cards", "events", "records", "history_rows", "groups"] {
            let error = serialized_error(ToolFailure::MeasuredTooLarge { actual: 225, limit: 200, unit });
            assert_eq!(error["actual"], 225);
            assert_eq!(error["limit"], 200);
            assert_eq!(error["unit"], unit);
            assert_eq!(error["limit_kind"], "unspecified");
            assert!(error.get("examined_count").is_none());
        }
        for unit in ["generated-private-unit\nreason=generated-private-content", "", "SCAN_BYTES"] {
            let failure = ToolFailure::MeasuredTooLarge { actual: 225, limit: 200, unit };
            let error = serialized_error(failure);
            assert_eq!(error["unit"], "unknown");
            assert_eq!(error["limit_kind"], "unspecified");
            assert_eq!(failure.reason(), "result_too_large");
            assert!(!error.to_string().contains("generated-private"));
        }
    }
}
