// SPDX-License-Identifier: MIT
use super::*;

std::thread_local! {
    static AUDIT_PROGRESS: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static STARTED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static SQLITE_RESERVE_LOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Nested native scan functions share the outer request's deadline. A detached
// snapshot caller can install this before its SQLite guard as well.
pub(crate) struct ScanClock(Option<Instant>, Option<u64>, bool);
impl ScanClock {
    pub(crate) fn new() -> Self {
        Self::new_at(Instant::now())
    }
    pub(crate) fn new_at(started: Instant) -> Self {
        let previous_progress = AUDIT_PROGRESS.with(|slot|slot.get());
        let previous_reserve = SQLITE_RESERVE_LOW.with(|slot|slot.get());
        Self(STARTED.with(|slot| { let previous = slot.get(); slot.set(Some(previous.unwrap_or(started))); if previous.is_none() {
            AUDIT_PROGRESS.with(|slot|slot.set(None));
            SQLITE_RESERVE_LOW.with(|slot|slot.set(false));
        } previous }), previous_progress, previous_reserve)
    }
}
impl Drop for ScanClock {
    fn drop(&mut self) { STARTED.with(|slot| slot.set(self.0));
        if self.0.is_none() {
            AUDIT_PROGRESS.with(|slot|slot.set(self.1));
            SQLITE_RESERVE_LOW.with(|slot|slot.set(self.2));
        }
    }
}
pub(crate) fn started() -> Instant { STARTED.with(|slot| slot.get()).unwrap_or_else(Instant::now) }
// Optional diagnostics stop cooperatively; the request's SQLite interrupt
// handler and its failure latch remain authoritative for all required work.
pub(crate) fn note_sqlite_remaining(instructions: u64) {
    if instructions <= 200_000 && STARTED.with(|slot|slot.get().is_some()) {
        SQLITE_RESERVE_LOW.with(|slot|slot.set(true));
    }
}
pub(crate) fn sqlite_reserve_low() -> bool { SQLITE_RESERVE_LOW.with(|slot|slot.get()) }
pub(super) fn check_since(started: Instant) -> Result<()> {
    #[cfg(test)]
    if TEST_LIMITS.with(|slot|slot.get().timeout_after).zip(AUDIT_PROGRESS.with(|slot|slot.get()))
        .is_some_and(|(after,examined)|examined>=after) {
        return Err(Error::too_large(SCAN_MILLIS,SCAN_MILLIS,"milliseconds"));
    }
    let elapsed = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    if elapsed >= SCAN_MILLIS { return Err(Error::too_large(elapsed, SCAN_MILLIS, "milliseconds")); }
    Ok(())
}
pub(crate) fn check_deadline() -> Result<()> {
    STARTED.with(|slot| slot.get()).map_or(Ok(()), check_since)
}

pub(crate) fn set_audit_progress(examined: u64) { AUDIT_PROGRESS.with(|slot|slot.set(Some(examined))); }
pub(crate) fn with_audit_progress(error: Error) -> Error {
    match AUDIT_PROGRESS.with(|slot|slot.get()) { Some(examined)=>error.with_mcp_progress(examined), None=>error }
}

#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub(super) struct TestLimits {
    pub working_bytes: Option<usize>,
    pub timeout_after: Option<u64>,
    pub sqlite_instructions: Option<u64>,
}
#[cfg(test)]
std::thread_local! {
    static TEST_LIMITS: std::cell::Cell<TestLimits> = const { std::cell::Cell::new(TestLimits {
        working_bytes: None, timeout_after: None, sqlite_instructions: None,
    }) };
}
pub(super) fn working_limit() -> usize {
    #[cfg(test)]
    if let Some(limit)=TEST_LIMITS.with(|slot|slot.get().working_bytes) {return limit;}
    WORK_BYTES
}
#[cfg(test)]
pub(crate) fn instruction_limit(default:u64)->u64 {
    TEST_LIMITS.with(|slot|slot.get().sqlite_instructions).unwrap_or(default)
}
#[cfg(test)]
pub(super) fn with_test_limits<T>(limits:TestLimits, f:impl FnOnce()->T)->T {
    struct Restore(TestLimits);
    impl Drop for Restore {fn drop(&mut self) {TEST_LIMITS.with(|slot|slot.set(self.0));}}
    let _restore=Restore(TEST_LIMITS.with(|slot|slot.replace(limits)));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_reserve_is_shared_by_nested_clocks_and_restored_between_requests() {
        assert!(!sqlite_reserve_low());
        note_sqlite_remaining(0);
        assert!(!sqlite_reserve_low());
        {
            let _clock = ScanClock::new();
            note_sqlite_remaining(200_001);
            assert!(!sqlite_reserve_low());
            {
                let _nested = ScanClock::new();
                note_sqlite_remaining(200_000);
                assert!(sqlite_reserve_low());
            }
            note_sqlite_remaining(SQLITE_INSTRUCTIONS);
            assert!(sqlite_reserve_low());
        }
        let _next = ScanClock::new();
        assert!(!sqlite_reserve_low());
    }

    #[test]
    fn detached_clock_keeps_admission_deadline_and_completed_audit_progress() {
        assert!(STARTED.with(|slot|slot.get()).is_none());
        let started = Instant::now() - Duration::from_millis(SCAN_MILLIS + 1);
        {
            let _clock = ScanClock::new_at(started);
            {
                let _nested = ScanClock::new();
                set_audit_progress(17);
                assert_eq!(super::started(), started);
            }
            let error = check_deadline().map_err(with_audit_progress).unwrap_err();
            assert_eq!(error.mcp_progress, Some(17));
            let (actual, limit, unit) = error.mcp_size.unwrap();
            assert!(actual >= limit);
            assert_eq!((limit, unit), (SCAN_MILLIS, "milliseconds"));
        }
        assert!(STARTED.with(|slot|slot.get()).is_none());
        assert!(AUDIT_PROGRESS.with(|slot|slot.get()).is_none());
    }
}
