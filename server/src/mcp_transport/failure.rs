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
    UnsupportedCollection,
    Busy,
    AttachmentInvalid,
    AttachmentUnavailable,
    AttachmentConflict,
    Internal,
}
impl ToolFailure {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::NotFound => "not_found", Self::NoMatchingCards => "no_matching_cards", Self::Conflict | Self::CollectionRevisionConflict => "conflict",
            Self::InvalidInput => "invalid_input", Self::ResultTooLarge | Self::MeasuredTooLarge {..} => "result_too_large",
            Self::UnsupportedCollection => "unsupported_collection", Self::Busy => "busy",
            Self::AttachmentInvalid => "attachment_invalid", Self::AttachmentUnavailable => "attachment_unavailable",
            Self::AttachmentConflict => "attachment_conflict", Self::Internal => "internal_error",
        }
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
            Self::ResultTooLarge | Self::MeasuredTooLarge {..} => "The data exceeds the tool's size limit. Send less content, narrow the search or request a smaller page.",
            Self::UnsupportedCollection => "This collection is not supported for this operation. Use a supported collection.",
            Self::Busy => "The collection is busy. The write did not commit. Retry after one second.",
            Self::AttachmentInvalid => "Use a supported image, audio file or PDF within 8 MiB per file and 16 MiB per call. The note was not changed.",
            Self::AttachmentUnavailable => "The attachment is unavailable. Use files + file_fields first where supported. If direct transfer is unavailable, call prepare_media_upload for each file, POST its local bytes to upload_url with exactly one Authorization: Bearer upload_id header and Content-Type: application/octet-stream, then create_note or edit_note with uploads before expires_at. Keep upload_id out of URLs and chat. No browser, sign-in or user action is needed. The note was not changed.",
            Self::AttachmentConflict => "The media state changed or its saved name is occupied. The note was not changed. Check the collection before trying again.",
            Self::Internal => "The operation could not be completed. Check the current collection state before deciding whether to try again.",
        };
        if let Self::MeasuredTooLarge {actual,limit,unit}=self {
            return serde_json::json!({"error":{"code":code,"message":message,"actual":actual,"limit":limit,"unit":unit}});
        }
        if matches!(self, Self::Busy) {
            serde_json::json!({"error":{"code":code, "message":message, "retryable":true, "retry_after_ms":1000,
                "write_committed":false}})
        } else { serde_json::json!({"error":{"code":code, "message":message}}) }
    }
}
