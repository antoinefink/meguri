// SPDX-License-Identifier: MIT
//! Native-only adapters for the shared backend's focused unit suites. These
//! modules are excluded from Wasm; the Worker never uses a host filesystem or
//! schedules Tokio cache work.
pub(crate) mod error {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum McpDiagnosticDetail {
        CollectionAccess,
        CollectionStorage,
        CollectionOpen,
        SqliteOpen,
        SqliteOpenBusy,
        SqliteAccess,
        SqliteAccessBusy,
    }
}
pub(crate) mod crypto {
    pub(crate) use crate::credential::same_digest;
    pub(crate) fn digest(bytes: &[u8]) -> [u8; 32] {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).into()
    }
}
pub(crate) mod storage {
    use crate::{Error, Result};
    use std::path::Path;
    pub(crate) fn private_collection_file(path: &Path) -> Result<()> {
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.file_type().is_file() {
            return Err(Error::new("storage_unavailable"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(Error::new("storage_unavailable"));
            }
        }
        Ok(())
    }
    pub(crate) struct DataRoot;
    pub(crate) mod collection {
        pub(crate) struct ReadPin;
    }
    impl DataRoot {
        // The native test adapter never owns a production root or read pin.
        // Optional candidate-cache setup fails and uses authoritative search.
        pub(crate) fn pin_collection(&self, _: &Path) -> Result<collection::ReadPin> {
            Err(Error::new("storage_unavailable"))
        }
    }
}
