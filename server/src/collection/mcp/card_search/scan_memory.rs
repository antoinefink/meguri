// SPDX-License-Identifier: MIT
use super::*;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

// Compiled automata, lazy DFA cache and engine overhead, per live SQLite aux
// entry. These reservations coexist with row scratch and the bounded ID vector.
const ENTRY: usize = 2 * 1024 * 1024;
const CACHE: usize = 32 * 1024 * 1024;
std::thread_local! {
    static RETAINED: std::cell::RefCell<Option<Arc<AtomicUsize>>> = const { std::cell::RefCell::new(None) };
}
pub(super) fn start() { RETAINED.with(|slot|*slot.borrow_mut()=Some(Arc::new(AtomicUsize::new(0)))); }
pub(super) fn reset() { RETAINED.with(|slot|*slot.borrow_mut()=None); }
pub(super) fn retained()->usize { RETAINED.with(|slot|slot.borrow().as_ref().map_or(0,|bytes|bytes.load(Ordering::Relaxed))) }
pub(super) struct Reservation(Option<Arc<AtomicUsize>>);
impl Reservation {
    pub(super) fn new()->rusqlite::Result<Self> {
        let owner=RETAINED.with(|slot|slot.borrow().clone());
        if let Some(bytes)=&owner {
            let actual=bytes.fetch_add(ENTRY,Ordering::Relaxed).saturating_add(ENTRY);
            if actual>CACHE {
                bytes.fetch_sub(ENTRY,Ordering::Relaxed);
                return Err(scalar_too_large(actual as u64,CACHE as u64));
            }
        }
        Ok(Self(owner))
    }
}
impl Drop for Reservation {
    fn drop(&mut self) { if let Some(bytes)=&self.0 {bytes.fetch_sub(ENTRY,Ordering::Relaxed);} }
}
