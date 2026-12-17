// SPDX-License-Identifier: MIT
//! Diagnostic and crypto seams for the small Wasm host error type.
use crate::Error;
#[derive(Clone, Copy)]
pub(super) enum Detail { CollectionAccess, SqliteAccess, SqliteAccessBusy, SqliteOpen, SqliteOpenBusy }
pub(super) trait Diagnostics {
    fn with_mcp_detail(self, _: Detail) -> Self;
    fn mcp_storage_detail(self, _: Detail) -> Self;
}
impl Diagnostics for Error {
    fn with_mcp_detail(self, _: Detail) -> Self {
        // Browse may render malformed content as unavailable, but an observed
        // SQLite access failure must propagate as storage failure.
        if self.code == "unsupported_collection" { Error::new("storage_unavailable") } else { self }
    }
    fn mcp_storage_detail(self, _: Detail) -> Self { self }
}
pub(super) mod crypto {
    use sha2::{Digest, Sha256};
    use subtle::ConstantTimeEq;
    pub fn digest(bytes: &[u8]) -> [u8;32] { Sha256::digest(bytes).into() }
    pub fn same_digest(a: &[u8], b: &[u8]) -> bool { bool::from(a.ct_eq(b)) }
}
