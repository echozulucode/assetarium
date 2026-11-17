//! Assetarium core. Contracts: `docs/implementation-plan.md` (contract_version 1).
//!
//! Module ownership (implementation-plan §13): only the lead edits this file.
// WP-00 scaffold: stubs carry `todo!()` bodies and unread fields. The lead removes this allow
// when Phase 1 merges (issue tracked in docs/issues.yaml).
#![allow(dead_code, unused_variables)]

// WP-11
pub mod clock;
pub mod error;
pub mod id;
pub mod relpath;
pub mod slug;
pub mod types;
// WP-12
pub mod lock;
pub mod manifest;
pub mod pack;
pub mod scan;
pub mod yamlio;
// WP-13
pub mod group;
pub mod refs;
pub mod rules;
// WP-14 (ledger/{mod,guard,write}); WP-31 (ledger/reconcile)
pub mod ledger;
// WP-15
pub mod paths;
// WP-17 (index/*, search/{query,ranking,catalog}); WP-23 (search/{lists,related})
pub mod index;
pub mod search;
// WP-31
pub mod subpack;

pub use error::{CoreError, GuardError, PathError};
pub use relpath::RelPath;
