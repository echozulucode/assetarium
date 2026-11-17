//! Ledger (`assets.ndjson`). Owner: WP-14 (mod, guard, write), WP-31 (reconcile).
//! Contract: implementation-plan §4.4, §5.5.
//!
//! The line types below were fixed by the lead before WP-14 and WP-17 ran in parallel, so both
//! build against the same shapes. Field declaration order is the serialized key order (§4.4).
//! Changing them needs the lead. Only the lead adds or removes submodules here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::types::{AssetId, BlobHash, ContentHash, Handle, PackId, ReleaseVersion, SubpackId};

pub mod guard;
pub mod reconcile;
pub mod write;

/// Ledger format version written in the header (`$ledger`).
pub const LEDGER_FORMAT: u32 = 1;

/// First line of `assets.ndjson`. The header is the commit point (§4.4 [H4]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerHeader {
    #[serde(rename = "$ledger")]
    pub format: u32,
    pub pack: PackId,
    pub release: ReleaseVersion,
    pub seq: u32,
    /// BLAKE3 of the previous ledger file; `None` for the first ledger of a pack.
    pub prev: Option<BlobHash>,
    pub assets: usize,
    pub active: usize,
    pub tombstoned: usize,
    pub created: String,
}

/// One file of a representation or companion inside a ledger line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerFile {
    pub p: String,
    pub h: ContentHash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerCompanion {
    pub p: String,
    pub h: ContentHash,
    /// `ref` | `sibling` | `rule`
    pub via: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LedgerStatus {
    Active,
    Tombstoned,
}

/// One asset line, sorted by `id` (§4.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub id: AssetId,
    pub handle: Handle,
    pub subpack: SubpackId,
    /// `key()`-normalized logical key below the sub-pack folder.
    pub key: String,
    pub name: String,
    pub media: String,
    /// Format id -> representation file.
    pub reps: BTreeMap<String, LedgerFile>,
    /// Format id -> companion files of that representation.
    pub companions: BTreeMap<String, Vec<LedgerCompanion>>,
    pub first_seen: ReleaseVersion,
    pub last_seen: ReleaseVersion,
    pub changed_in: Option<ReleaseVersion>,
    pub status: LedgerStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub old_handles: Vec<Handle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<AssetId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
}

/// A whole ledger in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub header: LedgerHeader,
    pub entries: Vec<LedgerEntry>,
}
