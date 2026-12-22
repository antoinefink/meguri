// SPDX-License-Identifier: MIT
// Path modules are compiled directly; no build-time source generation or copies.
#[path = "../../../src/collection/changes.rs"]
pub(crate) mod changes;
#[path = "../../../src/collection/chunks.rs"]
pub(crate) mod chunks;
#[path = "../../../src/collection/graves.rs"]
pub(crate) mod graves;
#[path = "../../../src/collection/mcp/mod.rs"]
pub(crate) mod mcp;
#[path = "../../../src/collection/model_adapter.rs"]
pub mod model_adapter;
#[path = "../../../src/collection/notes.rs"]
pub mod notes;
#[path = "../../../src/collection/objects.rs"]
pub mod objects;
#[path = "../../../src/collection/sanity.rs"]
pub(crate) mod sanity;
#[path = "../../../src/collection/statements.rs"]
pub(crate) mod statements;
#[path = "../../../src/collection/unicase.rs"]
pub mod unicase;
#[path = "../../../src/collection/validation.rs"]
pub mod validation;
pub(crate) mod session {
    pub(crate) use crate::normal::{Round, unsupported};
}
#[cfg(not(target_arch = "wasm32"))]
#[path = "../../../src/collection/schema.rs"]
pub mod schema;
#[cfg(target_arch = "wasm32")]
pub mod schema {
    pub use super::validation::validate;
    pub const TABLES: &[&str] = &[
        "col",
        "notes",
        "cards",
        "revlog",
        "graves",
        "deck_config",
        "config",
        "tags",
        "fields",
        "templates",
        "notetypes",
        "decks",
    ];
    pub fn invalid() -> crate::Error {
        crate::Error::new("invalid_collection")
    }
}
