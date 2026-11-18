//! SQLite index (`index.sqlite3`) and cache (`cache.sqlite3`). Owner: WP-17. Contract: implementation-plan §6.
//! Only the lead adds or removes submodules here.

pub mod build;
pub mod read;
pub mod schema;
pub mod sync;
