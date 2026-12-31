// SPDX-License-Identifier: MIT
//! Application seam. Authority is server-owned and deliberately generic here.
use super::{descriptors::*, inputs::ToolCall};
use axum::{http::HeaderMap, response::Response};
pub use crate::error::McpDiagnosticDetail;
use serde::Serialize;
use std::{collections::BTreeMap, future::Future, pin::Pin};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Protocol metadata only. The ID is for a denied tool-result envelope, never
/// an account identity. No tenant, device or collection selector is supplied.
pub struct AuthorizationRequest<'a> {
    pub headers: &'a HeaderMap,
    pub required: Access,
    pub rpc_id: Option<&'a serde_json::Value>,
    pub tool_name: Option<&'a str>,
}

/// Why the API refused a credential. An OAuth access token gets the server's
/// own Bearer challenge, so a client can refresh or ask for more access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiRefusal { InvalidKey, ReadOnlyKey, InvalidToken(String), InsufficientScope(String), Unavailable }

/// Implement with the MCP bearer verifier, never browser/native credentials.
/// Resolve/validate this request's grant, canonical resource, expiration and
/// credential generation, and enforce the COMPLETE required scope set here.
/// Return OAuth denials at the HTTP boundary (401/403 plus Bearer challenge).
/// A server-owned client binding may instead return the specified tool-level
/// challenge for write step-up. Never use body fields to select an account.
/// Implementations must not log headers, tokens, body data or challenge state.
pub trait Authorizer<A>: Send + Sync + 'static {
    fn authorize<'a>(&'a self, request: AuthorizationRequest<'a>)
        -> BoxFuture<'a, Result<A, Response>>;
    /// The API's bearer: an API key, or an OAuth access token of `/mcp`.
    fn authorize_api<'a>(&'a self, _headers: &'a HeaderMap, _required: Access)
        -> BoxFuture<'a, Result<A, ApiRefusal>> { Box::pin(async { Err(ApiRefusal::InvalidKey) }) }
    /// The same refusal for an authority that ended, or lacks access, after
    /// `authorize_api` admitted it.
    fn refuse_api(&self, _authority: &A, _status: axum::http::StatusCode, _required: Access) -> ApiRefusal { ApiRefusal::Unavailable }
    /// What the tool-call log may say about a verified authority (M17).
    /// Calls without it are not logged.
    #[cfg(meguri_native_server)]
    fn caller(&self, _authority: &A) -> Option<super::activity::Caller> { None }
}

/// All operations use the supplied authority, not any collection/tenant selector.
/// The backend owns bounded collection admission, blocking-worker isolation,
/// publication pinning, cursor/revision authentication, and grant rechecks at
/// admission, before releasing reads, and under the write barrier through commit.
/// Enforce the item/byte limits while reading/building, BEFORE growing results.
/// A dropped HTTP caller must not abandon a live durable worker or release its
/// root/barrier/admission ownership; that worker retains its own ownership.
pub trait Backend<A>: Send + Sync + 'static {
    fn dispatch(&self, authority: A, call: ToolCall)
        -> BoxFuture<'_, Result<ToolOutput, DispatchFailure>>;
}

/// Late OAuth failures must bypass the HTTP-success tool envelope. The bridge
/// supplies the same server-built challenge used by its HTTP authorizer.
pub enum DispatchFailure {
    Tool(ToolFailure),
    Diagnosed { failure: ToolFailure, detail: McpDiagnosticDetail },
    Challenge(Response),
}
impl From<ToolFailure> for DispatchFailure {
    fn from(failure: ToolFailure) -> Self { Self::Tool(failure) }
}

#[derive(Debug, Serialize)]
pub struct Note {
    #[serde(skip_serializing_if="Option::is_none")]
    pub added_at: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub edited_at: Option<String>,
    pub note_id: String,
    pub note_type_id: String,
    pub fields: BTreeMap<String, String>,
    pub tags: Vec<String>,
    pub revision: String,
}
#[derive(Debug, Serialize)]
pub struct Deck {
    pub deck_id: String,
    pub name: String,
    pub filtered: bool,
}
#[derive(Debug, Serialize)]
pub struct NoteType {
    pub note_type_id: String,
    pub name: String,
    pub field_names: Vec<String>,
}
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ToolOutput {
    #[cfg(meguri_native_server)]
    Management(serde_json::Value),
    Read(serde_json::Value),
    #[cfg(meguri_native_server)]
    Preview {
        #[serde(flatten)]
        value: serde_json::Value,
        #[serde(skip)]
        media: serde_json::Value,
    },
    Notes { notes: Vec<Note>, next_cursor: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        scan_incomplete: bool },
    Catalog { decks: Vec<Deck>, note_types: Vec<NoteType>, next_cursor: Option<String> },
    Changed { note_id: String, revision: String },
    Download { download_url: String, download_token: String, expires_at: String },
    Upload { upload_id: String, upload_url: String, expires_at: String },
    #[cfg(meguri_native_server)]
    Uploads { upload_ids: Vec<String>, upload_url: String, expires_at: String },
    #[cfg(meguri_native_server)]
    StoredMedia { filenames: Vec<String> },
}
impl ToolOutput {
    pub(super) fn into_preview_media(self) -> Option<serde_json::Value> {
        match self {
            #[cfg(meguri_native_server)]
            Self::Preview { media, .. } => Some(media),
            _ => None,
        }
    }
    pub(super) fn bounded(&self) -> bool {
        let text = |s: &str| s.len() <= MAX_STRING_BYTES;
        let handle = |v: &Option<String>| v.as_ref().is_none_or(|s| s.len() <= MAX_HANDLE_BYTES);
        match self {
            #[cfg(meguri_native_server)]
            Self::Management(value) => value.is_object() && super::json::encode(value,super::MAX_RESULT_BYTES).is_ok(),
            Self::Read(value) => value.is_object() && super::json::encode(value,512*1024).is_ok(),
            #[cfg(meguri_native_server)]
            Self::Preview { value, .. } => value.is_object() && super::json::encode(value,512*1024).is_ok(),
            Self::Notes { notes, next_cursor, scan_incomplete } => notes.len() <= MAX_PAGE_ITEMS && handle(next_cursor)
                && (!scan_incomplete || next_cursor.is_some())
                && notes.iter().all(|n| n.fields.len() <= MAX_FIELDS && n.tags.len() <= MAX_TAGS
                    && n.revision.len() <= MAX_HANDLE_BYTES
                    && n.added_at.as_ref().is_none_or(|v|v.len()<=64)
                    && n.edited_at.as_ref().is_none_or(|v|v.len()<=64)
                    && n.fields.iter().all(|(k,v)| text(k) && text(v))
                    && n.tags.iter().all(|v| text(v))),
            Self::Catalog { decks, note_types, next_cursor } =>
                decks.len().saturating_add(note_types.len()) <= MAX_PAGE_ITEMS && handle(next_cursor)
                && decks.iter().all(|d| text(&d.name))
                && note_types.iter().all(|n| text(&n.name) && n.field_names.len() <= MAX_FIELDS
                    && n.field_names.iter().all(|s| text(s))),
            Self::Changed { revision, .. } => revision.len() <= MAX_HANDLE_BYTES,
            Self::Download { download_url, download_token, expires_at } => download_url.len() <= MAX_HANDLE_BYTES
                && download_token.len() == 43 && crate::crypto::bearer(download_token).is_ok() && expires_at.len() <= 64,
            Self::Upload { upload_id,upload_url,expires_at } => upload_id.len() == 43 && crate::crypto::bearer(upload_id).is_ok()
                && upload_url.len() <= MAX_HANDLE_BYTES && expires_at.len() <= 64,
            #[cfg(meguri_native_server)]
            Self::Uploads { upload_ids,upload_url,expires_at } => (1..=100).contains(&upload_ids.len())
                && upload_ids.iter().enumerate().all(|(i,id)| super::inputs::canonical_upload_id(id)
                    && !upload_ids[..i].contains(id))
                && upload_url.len() <= MAX_HANDLE_BYTES && expires_at.len() <= 64,
            #[cfg(meguri_native_server)]
            Self::StoredMedia { filenames } => (1..=100).contains(&filenames.len())
                && filenames.iter().all(|name| !name.is_empty() && name.len()<=MAX_HANDLE_BYTES),
        }
    }
}

pub use super::failure::ToolFailure;
