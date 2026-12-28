// SPDX-License-Identifier: MIT
//! Collection-only MCP backend (M4–M6, C7). No transport or credential parsing.
//!
//! The adapter supplies a server-resolved path and an Authority for the exact
//! original grant/account/publication. The adapter queues MCP collection jobs
//! for at most six seconds, then writes refuse publication contention and an
//! active native writer immediately; reads may wait up to 500 ms asynchronously
//! for publication before the worker and any collection state lock. Its guard
//! must retain both admission locks through commit (and
//! through the final read check), including cancellation of the blocking worker.
//! Never implement admission using native round retirement. Schedule WAL
//! checkpoint maintenance separately; MCP disables automatic/close checkpoints.
//! All methods are
//! synchronous: run them on the server's bounded blocking collection executor.
pub(crate) mod browse;
#[cfg(meguri_native_server)]
pub(crate) mod study;
mod input;
mod read;
mod read_registry;
mod card_search;
mod inspect;
#[cfg(meguri_native_server)]
pub(crate) mod scan;
#[cfg(meguri_native_server)]
pub(crate) use inspect::bulk;
mod history;
mod integrity;
#[cfg(meguri_native_server)]
pub(crate) use crate::mcp_transport::json as read_json;
#[cfg(not(meguri_native_server))]
#[path = "../../mcp_transport/json.rs"]
pub(crate) mod read_json;
mod browse_projection;
#[cfg(not(target_arch = "wasm32"))]
mod search_index;
#[cfg(target_arch = "wasm32")]
#[path = "wasm_search.rs"]
mod search_index;
#[cfg(not(target_arch = "wasm32"))]
mod search_cache;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use search_cache::SearchCache;
pub(crate) use search_index::SearchIndex;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use search_cache::BuildBoundary;
pub(crate) mod tokens;
mod write;
mod generation;
#[cfg(meguri_native_server)]
mod manual;
#[cfg(meguri_native_server)]
mod batch;
#[cfg(meguri_native_server)]
mod organization;
#[cfg(meguri_native_server)]
mod authoring;
#[cfg(meguri_native_server)]
pub(crate) mod management;
#[cfg(meguri_native_server)]
pub mod safety;
#[cfg(meguri_native_server)]
pub(crate) mod maintenance;
#[cfg(all(test, not(target_arch = "wasm32")))] mod tests;

pub use input::{CatalogInput, CatalogKind, CreateInput, EditInput, Fields, SearchInput, SearchOrder};
use crate::{Error, Result};
#[cfg(not(target_arch = "wasm32"))]
use crate::{error::McpDiagnosticDetail as Detail, crypto};
#[cfg(target_arch = "wasm32")]
mod portable;
#[cfg(target_arch = "wasm32")]
use crate::credential as crypto;
#[cfg(target_arch = "wasm32")]
use portable::{Detail, Diagnostics};
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, path::Path};

pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
pub const MAX_RESULT_BYTES: usize = 512 * 1024;
pub const MAX_RECORD_BYTES: usize = 128 * 1024;
pub const MAX_OBJECT_BYTES: usize = 512 * 1024;
pub const MAX_FIELDS: usize = 256;
pub const MAX_TEMPLATES: usize = 500;
pub const MAX_TAGS: usize = 256;
pub const MAX_CANDIDATES: usize = 200;
pub const MAX_PAGE_WORK_BYTES: usize = 2 * 1024 * 1024;
const TOKEN_RESERVE: usize = 2048;

/// Server-owned identity, never populated from tool arguments. Publication must
/// change on every full replacement, even if the replacement bytes are equal.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Context { pub account: String, pub publication: String }

pub trait Authority {
    type Guard;
    fn context(&self) -> &Context;
    /// Validate read or read+write scope, original grant, expiry, account
    /// credential generation, and pinned publication under the acquired guard.
    /// Contention returns busy(); no waits on a barrier or a native round.
    fn admit(&self, write: bool) -> Result<Self::Guard>;
    /// Revalidate the same authority and publication. Called before releasing
    /// reads and immediately before COMMIT, with the admission guard still held.
    fn recheck(&self, guard: &Self::Guard) -> Result<()>;
    /// Native M12 only: verify a durable point under the held publication guard.
    #[cfg(meguri_native_server)]
    fn verify_safety(&self, _point: &str) -> Result<()> { Err(Error::new("conflict")) }
    /// Promote verified preview recovery to full durable retention before intent.
    #[cfg(meguri_native_server)]
    fn retain_safety(&self, _point: &str) -> Result<i64> { Err(Error::new("conflict")) }
}

/// Core-owned seams, so collection work needs no new dependency graph. The
/// production adapter must use the U21 clock, R1875 randomness, and exactly P4's
/// seeded StdRng calculation. A failure rolls back the complete operation.
pub trait WriteRuntime {
    fn now_millis(&self) -> Result<i64>;
    fn guid_random_u64(&self) -> Result<u64>;
    fn random_position(&self, counter: u32) -> Result<u32>;
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteResult {
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub added_at: Option<String>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub edited_at: Option<String>,
    pub note_id: String,
    pub note_type_id: String,
    pub fields: BTreeMap<String, String>,
    pub tags: Vec<String>,
    pub revision: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct SearchResult {
    pub notes: Vec<NoteResult>, pub next_cursor: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scan_incomplete: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct DeckResult { pub deck_id: String, pub name: String, pub filtered: bool }
#[derive(Debug, Serialize, Deserialize)]
pub struct NoteTypeResult { pub note_type_id: String, pub name: String, pub field_names: Vec<String> }
#[derive(Debug, Serialize, Deserialize)]
pub struct CatalogResult {
    pub decks: Vec<DeckResult>, pub note_types: Vec<NoteTypeResult>, pub next_cursor: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct WriteResult { pub note_id: String, pub revision: String }

/// Keep one secret per service, stable for the desired handle lifetime. Keys
/// must be server-generated and separate from client-controlled credentials.
/// Rotating it deliberately invalidates outstanding revisions/cursors.
pub struct Backend { key: [u8; 32] }
impl Backend {
    pub fn new(key: [u8; 32]) -> Self { Self { key } }
    /// Parse raw arguments, before Value/map conversion can erase duplicates.
    pub fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
        if bytes.len() > MAX_REQUEST_BYTES { return Err(invalid()); }
        serde_json::from_slice(bytes).map_err(|_| invalid())
    }
    /// Use this one value for structuredContent and for JSON text content.
    pub fn result_json(value: &impl Serialize) -> Result<String> {
        let bytes = serde_json::to_string(value).map_err(|_| unsupported())?;
        if bytes.len() > MAX_RESULT_BYTES {
            #[cfg(meguri_native_server)]
            return Err(Error::too_large(bytes.len() as u64,MAX_RESULT_BYTES as u64,"result_bytes"));
            #[cfg(not(meguri_native_server))]
            return Err(too_large());
        }
        Ok(bytes)
    }
    pub(crate) fn transaction<A: Authority, T>(&self, path: &Path, authority: &A, write: bool,
        f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.transaction_with_hook(path, authority, write, f, None)
    }
    fn transaction_with_hook<A: Authority, T>(&self, path: &Path, authority: &A, write: bool,
        f: impl FnOnce(&Connection) -> Result<T>, before_commit: Option<&mut dyn FnMut() -> Result<()>>) -> Result<T> {
        self.transaction_with_deck_budget(path, authority, write, false, |c,_| f(c), before_commit)
    }
    fn transaction_with_deck_budget<A: Authority, T>(&self, path: &Path, authority: &A, write: bool, deck_read: bool,
        f: impl FnOnce(&Connection, Option<&read::DeckBudget>) -> Result<T>, before_commit: Option<&mut dyn FnMut() -> Result<()>>) -> Result<T> {
        self.transaction_inner(path, authority, write, deck_read, None, f, before_commit)
    }
    fn transaction_inner<A: Authority, T>(&self, path: &Path, authority: &A, write: bool, deck_read: bool, bounded_read: Option<&str>,
        f: impl FnOnce(&Connection, Option<&read::DeckBudget>) -> Result<T>, mut before_commit: Option<&mut dyn FnMut() -> Result<()>>) -> Result<T> {
        #[cfg(meguri_native_server)]
        let _scan_clock=matches!(bounded_read,Some("bulk_scan" | "count_cards" | "simulate_workload")).then(bulk::ScanClock::new);
        #[cfg(meguri_native_server)]
        let _read_limit=ReadLimitScope::new();
        #[cfg(all(not(target_arch = "wasm32"),meguri_native_server))]
        let read_started=if _scan_clock.is_some() {bulk::scan_started()}else{std::time::Instant::now()};
        #[cfg(all(not(target_arch = "wasm32"),not(meguri_native_server)))]
        let read_started=std::time::Instant::now();
        let context = authority.context();
        if context.account.len() > 256 || context.publication.len() > 256 { return Err(unsupported()); }
        let guard = authority.admit(write)?;
        #[cfg(not(target_arch = "wasm32"))]
        let mut c = super::schema::open_mcp(path, write)?;
        #[cfg(target_arch = "wasm32")]
        let mut c = crate::authority::connection(path.to_str().ok_or_else(unsupported)?, false)?;
        #[cfg(not(target_arch = "wasm32"))]
        let budget = if deck_read { read::DeckBudget::install(&mut c).ok() } else { None };
        #[cfg(not(target_arch = "wasm32"))]
        let read_interrupted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(name) = bounded_read {
            let (ticks, millis) = (2000, 500);
            // Only native collection scans receive the larger allowance. Other
            // inspection tools and the Worker's own request hook keep theirs.
            #[cfg(meguri_native_server)]
            let (ticks, millis) = if name=="bulk_scan" {
                ((bulk::SQLITE_INSTRUCTIONS/1000) as u32,bulk::SCAN_MILLIS)
            } else if matches!(name,
                "get_review_history" | "get_card_history" | "get_collection_stats"
                | "get_study_activity" | "get_due_forecast" | "search_cards"
                | "search_notes" | "audit_cards" | "count_cards" | "simulate_workload"
                | "check_collection" | "find_duplicates") {
                (300_000, history::WORK_MILLIS)
            } else { (ticks, millis) };
            #[cfg(all(test,meguri_native_server))]
            let ticks=if matches!(name,"bulk_scan" | "count_cards" | "simulate_workload") {(bulk::instruction_limit(u64::from(ticks)*1000)/1000).max(1) as u32}else{ticks};
            #[cfg(not(meguri_native_server))]
            let _ = name;
            let started = read_started;
            #[cfg(meguri_native_server)]
            let instruction_limit=u64::from(ticks)*1000;
            #[cfg(meguri_native_server)]
            bulk::note_sqlite_remaining(instruction_limit);
            let ticks = std::sync::atomic::AtomicU32::new(ticks);
            let interrupted = read_interrupted.clone();
            c.progress_handler(1000, Some(move || {
                if interrupted.load(std::sync::atomic::Ordering::Relaxed) { return true; }
                let remaining=ticks.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                #[cfg(meguri_native_server)]
                bulk::note_sqlite_remaining(u64::from(remaining.saturating_sub(1))*1000);
                let elapsed=started.elapsed().as_millis().min(u64::MAX as u128) as u64;
                let stop = remaining <= 1 || elapsed >= millis;
                if stop {
                    interrupted.store(true, std::sync::atomic::Ordering::Relaxed);
                    #[cfg(meguri_native_server)]
                    READ_LIMIT.with(|slot|slot.set(Some(if elapsed>=millis {(elapsed,millis,"milliseconds")}
                        else {(instruction_limit,instruction_limit,"sqlite_instructions")})));
                }
                stop
            })).map_err(sql_error)?;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = bounded_read;
        // Keep the host's whole-request SQLite instruction bound installed.
        #[cfg(target_arch = "wasm32")]
        let budget: Option<std::sync::Arc<read::DeckBudget>> = { let _ = deck_read; None };
        let tx = c.transaction_with_behavior(if write { TransactionBehavior::Immediate } else { TransactionBehavior::Deferred })
            .map_err(sql_error)?;
        let version: i64 = tx.query_row("SELECT ver FROM col WHERE id=1", [], |r| r.get(0)).map_err(sql_error)?;
        if version != 18 { return Err(unsupported()); }
        let outcome = f(&tx, budget.as_deref());
        #[cfg(not(target_arch = "wasm32"))]
        if read_interrupted.load(std::sync::atomic::Ordering::Relaxed) {
            // Preserve a scan's examined-candidate diagnostic when SQL aborts.
            if let Err(error)=outcome { if error.code=="result_too_large" {return Err(error);} }
            #[cfg(meguri_native_server)]
            if let Some(error)=read_limit_error() {return Err(bulk::with_audit_progress(error));}
            return Err(too_large());
        }
        #[cfg(meguri_native_server)]
        if bounded_read==Some("bulk_scan") {bulk::check_deadline().map_err(bulk::with_audit_progress)?;}
        let value = outcome.map_err(|e| e.mcp_storage_detail(Detail::CollectionAccess))?;
        authority.recheck(&guard)?;
        if let Some(hook) = before_commit.as_mut() {
            hook()?;
            // Media has its own durable commit. Its work may outlast the
            // original authority, even while publication remains guarded.
            authority.recheck(&guard)?;
        }
        tx.commit().map_err(sql_error)?;
        #[cfg(meguri_native_server)]
        if bounded_read==Some("bulk_scan") {bulk::check_deadline().map_err(bulk::with_audit_progress)?;}
        // This guard also owns any account/path pin and capacity reservation.
        Ok(value)
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub fn busy() -> Error { Error { retry_after: Some(1), ..Error::new("busy") } }
#[cfg(target_arch = "wasm32")]
pub fn busy() -> Error { Error::new("busy") }
fn invalid() -> Error { Error::new("invalid_input") }
fn conflict() -> Error { Error::new("conflict") }
fn unsupported() -> Error { Error::new("unsupported_collection") }
fn too_large() -> Error { Error::new("result_too_large") }
#[cfg(meguri_native_server)]
std::thread_local! {
    static READ_LIMIT:std::cell::Cell<Option<(u64,u64,&'static str)>>=const {std::cell::Cell::new(None)};
}
#[cfg(meguri_native_server)]
struct ReadLimitScope(Option<(u64,u64,&'static str)>);
#[cfg(meguri_native_server)]
impl ReadLimitScope {
    fn new()->Self {Self(READ_LIMIT.with(|slot|slot.take()))}
}
#[cfg(meguri_native_server)]
impl Drop for ReadLimitScope {fn drop(&mut self) {READ_LIMIT.with(|slot|slot.set(self.0));}}
#[cfg(meguri_native_server)]
fn read_limit_error()->Option<Error> {
    READ_LIMIT.with(|slot|slot.get()).map(|(actual,limit,unit)|Error::too_large(actual,limit,unit))
}
pub(super) fn sql_error(e: rusqlite::Error) -> Error {
    // SQLite may wrap failures from aux-data constructors as function errors.
    #[cfg(meguri_native_server)]
    if let Some(error)=card_search::take_limit_error() {return bulk::with_audit_progress(error);}
    #[cfg(meguri_native_server)]
    if matches!(&e,rusqlite::Error::SqliteFailure(detail,_) if detail.code==rusqlite::ErrorCode::OperationInterrupted) {
        if let Some(error)=read_limit_error() {return bulk::with_audit_progress(error);}
    }
    if matches!(&e,rusqlite::Error::SqliteFailure(detail,_) if detail.extended_code & 0xff==rusqlite::ffi::SQLITE_TOOBIG) {
        return too_large();
    }
    sql_error_at(e, Detail::SqliteAccess, Detail::SqliteAccessBusy, unsupported())
}
pub(super) fn sql_open_error(e: rusqlite::Error) -> Error {
    sql_error_at(e, Detail::SqliteOpen, Detail::SqliteOpenBusy, unsupported())
}
// Shared configuration used to erase raw SQLite failures into storage errors.
// Preserve that public classification while retaining directly observed locks.
pub(super) fn sql_open_storage_error(e: rusqlite::Error) -> Error {
    sql_error_at(e, Detail::SqliteOpen, Detail::SqliteOpenBusy, Error::new("storage_unavailable"))
}
fn sql_error_at(e: rusqlite::Error, failure: Detail, locked: Detail, fallback: Error) -> Error {
    match e {
        rusqlite::Error::SqliteFailure(ref detail, _) if matches!(detail.code,
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => busy().with_mcp_detail(locked),
        _ => fallback.with_mcp_detail(failure),
    }
}
fn size(value: &impl Serialize) -> Result<usize> {
    Ok(serde_json::to_vec(value).map_err(|_| unsupported())?.len())
}
