// SPDX-License-Identifier: MIT
//! Wasm uses authoritative keyset search with per-page row/byte bounds and
//! the connection's instruction limit. It never schedules a native cache job.
pub(crate) struct SearchIndex;
impl SearchIndex {
    pub(crate) fn candidates(&self, _: Option<i64>, _: Option<&str>, _: Option<&str>) -> Option<&[i64]> {
        None
    }
}
