//! In-memory search. Owner: WP-17 (query, ranking, catalog), WP-23 (lists, related). Contract: implementation-plan §7.
//! Only the lead adds or removes submodules here.

pub mod catalog;
pub mod lists;
pub mod query;
pub mod ranking;
pub mod related;
