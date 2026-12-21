// SPDX-License-Identifier: MIT
//! Export-like exception for three bounded, read-only native scans. Neither the
//! publication gate nor a metadata/files worker is retained by the long phase.
use super::*;
use crate::collection::schema;
use serde_json::Value;
use std::sync::{OnceLock, atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering}};
use std::time::Instant;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

// Process-wide, including bridges over different Service instances. Acquire
// before collection admission. Transport admission bounds FIFO waiters; they
// own no collection guard, pin, transaction or files worker while waiting.
fn capacity() -> Arc<Semaphore> {
    static CAPACITY: OnceLock<Arc<Semaphore>> = OnceLock::new();
    CAPACITY.get_or_init(|| Arc::new(Semaphore::new(2))).clone()
}

async fn acquire_capacity(capacity: Arc<Semaphore>, wait: Duration) -> Result<OwnedSemaphorePermit> {
    tokio::time::timeout(wait, capacity.acquire_owned()).await
        .map_err(|_| mcp::busy())?
        .map_err(|_| mcp::busy())
}

struct Cancellation(Arc<AtomicBool>);
impl Drop for Cancellation {
    fn drop(&mut self) { self.0.store(true, Ordering::Relaxed); }
}

struct Progress {
    start: Instant,
    instructions: AtomicU64,
    reason: AtomicU8,
    cancelled: Arc<AtomicBool>,
}
impl Progress {
    fn install(c: &mut rusqlite::Connection, cancelled: Arc<AtomicBool>) -> Result<Arc<Self>> {
        let progress = Arc::new(Self { start: Instant::now(), instructions: AtomicU64::new(0),
            reason: AtomicU8::new(0), cancelled });
        let callback = progress.clone();
        c.progress_handler(1000, Some(move || {
            let instructions = callback.instructions.fetch_add(1000, Ordering::Relaxed).saturating_add(1000);
            mcp::bulk::note_sqlite_remaining(mcp::bulk::SQLITE_INSTRUCTIONS.saturating_sub(instructions));
            let reason = if callback.cancelled.load(Ordering::Relaxed) { 3 }
                else if callback.start.elapsed() >= Duration::from_millis(mcp::bulk::SCAN_MILLIS) { 1 }
                else if instructions >= mcp::bulk::SQLITE_INSTRUCTIONS { 2 } else { 0 };
            if reason != 0 { callback.reason.store(reason, Ordering::Relaxed); }
            reason != 0
        }))?;
        Ok(progress)
    }

    fn finish<T>(&self, result: Result<T>) -> Result<T> {
        let millis = self.start.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        let error = match self.reason.load(Ordering::Relaxed) {
            3 => Some(mcp::busy()),
            2 => Some(Error::too_large(self.instructions.load(Ordering::Relaxed), mcp::bulk::SQLITE_INSTRUCTIONS, "sqlite_instructions")),
            _ if millis >= mcp::bulk::SCAN_MILLIS => Some(Error::too_large(millis, mcp::bulk::SCAN_MILLIS, "milliseconds")),
            _ if self.cancelled.load(Ordering::Relaxed) => Some(mcp::busy()),
            _ => None,
        };
        if let Some(mut error) = error {
            if let Some(examined) = result.as_ref().err().and_then(|e| e.mcp_progress) {
                error = error.with_mcp_progress(examined);
            }
            return Err(error);
        }
        result
    }
}

// Close the read transaction before releasing its independent collection pin;
// retain root and global capacity even when the awaiting request is cancelled.
struct Source {
    connection: rusqlite::Connection,
    _pin: ReadPin,
    _root: Arc<DataRoot>,
    _capacity: OwnedSemaphorePermit,
    progress: Arc<Progress>,
    path: PathBuf,
    context: Context,
    revision: String,
}

impl McpService {
    pub(super) async fn scan_read(&self, original: oauth::Authority, name: String, arguments: Value) -> Result<Value> {
        Backend::validate_read(&name, &arguments)?;
        if !mcp::scan::supports(&name, &arguments) { return Err(Error::new("invalid_input")); }
        let capacity = capacity();
        #[cfg(test)]
        let capacity = self.scan_capacity.clone().unwrap_or(capacity);
        let permit = acquire_capacity(capacity, Duration::from_secs(6)).await?;
        let cancellation = Cancellation(Arc::new(AtomicBool::new(false)));
        let cancelled = cancellation.0.clone();
        let source = self.execute(original.clone(), false, move |backend, path, a| {
            let guard = mcp::Authority::admit(a, false)?;
            let pin = a.held.root.pin_collection(path)?;
            let mut connection = schema::open_mcp(path, false)?;
            let progress = Progress::install(&mut connection, cancelled)?;
            let prepared = mcp::scan::begin(backend, &connection, &a.context);
            let revision = progress.finish(prepared)?;
            mcp::Authority::recheck(a, &guard)?;
            Ok(Source { connection, _pin: pin, _root: a.held.root.clone(), _capacity: permit,
                progress, path: path.to_owned(), context: a.context.clone(), revision })
        }).await?;
        self.service.pause("mcp_scan_pinned").await;
        let backend = self.backend.clone();
        #[cfg(any(test, feature = "test-hooks"))]
        let probe = self.probe.clone();
        let (path, context, revision, outcome) = tokio::task::spawn_blocking(move || {
            // Capture the complete owner, including otherwise-unused leases;
            // disjoint closure captures must not leave them in the async task.
            let source = source;
            let _clock = mcp::bulk::ScanClock::new_at(source.progress.start);
            // Snapshot admission may already have consumed instructions on a
            // different worker; seed this request scope before optional work.
            mcp::bulk::note_sqlite_remaining(mcp::bulk::SQLITE_INSTRUCTIONS.saturating_sub(
                source.progress.instructions.load(Ordering::Relaxed)));
            #[cfg(any(test, feature = "test-hooks"))]
            if let Some(probe) = &probe { probe(TestBoundary::ScanRunning); }
            let outcome = source.progress.finish(Ok(())).and_then(|()| {
                source.progress.finish(mcp::scan::read(&backend, &source.connection, &source.context, &name, &arguments))
            }).map_err(mcp::bulk::with_audit_progress);
            // Source owns all leases until synchronous work has really ended.
            (source.path.clone(), source.context.clone(), source.revision.clone(), outcome)
        }).await.map_err(|_| Error::new("storage_unavailable"))?;
        self.service.pause("mcp_scan_ready").await;
        // Rejoin the same FIFO admission path. Even errors may contain progress
        // counts: fence those as well before releasing any snapshot-derived data.
        self.execute(original, false, move |backend, current, a| {
            backend.transaction(current, a, false, |c| {
                let result = (|| {
                    if path != current || context != a.context { return Err(Error::new("conflict")); }
                    if mcp::management::expected_revision(backend, c, &context)? != revision {
                        return Err(Error::new("conflict"));
                    }
                    outcome
                })();
                // Refusals bypass transaction's success-only final check.
                // Revocation must also fence stale publication/revision errors.
                if result.is_err() { mcp::Authority::recheck(a, &a.held)?; }
                result
            })
        }).await
    }
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
