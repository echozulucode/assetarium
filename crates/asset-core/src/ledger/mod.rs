//! Ledger (`assets.ndjson`). Owner: WP-14 (mod, guard, write), WP-31 (reconcile). Contract: implementation-plan §4.4, §5.5.
//! Only the lead adds or removes submodules here.

pub mod guard;
pub mod reconcile;
pub mod write;
