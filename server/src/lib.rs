// SPDX-License-Identifier: MIT
//! Independently authored account service and native collection transfer.
#![forbid(unsafe_op_in_unsafe_fn)]
pub mod accounts;
pub mod backup_storage;
pub mod collection;
pub mod config;
pub mod crypto;
mod egress;
pub mod error;
pub mod httpapi;
pub mod limits;
pub mod mcp_transport;
mod mcp_dates;
mod mcp_service;
pub(crate) mod media;
pub mod protocol;
mod response;
pub mod storage;
pub mod webassets;
#[cfg(feature = "test-hooks")]
pub mod test_hooks;
pub use accounts::{Identity, NativeAuthority, Service};
pub use config::Config;
pub use error::{Error, Result};
pub use storage::DataRoot;

mod credential;
mod passkey;
mod signature;
