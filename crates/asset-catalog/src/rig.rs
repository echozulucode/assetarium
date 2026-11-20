//! Rig relation between assets (contract v5 §19.24.2). Owner: WP-71C (core-engineer).
//!
//! `exact` / `compatible` / `incompatible` from the normalized joint sets of the representative
//! analysis rows, computed from index `assets.rig` and cached analysis rows. Nothing is written:
//! `rig_signature`, the ledger and the index are unchanged. Joint names are untrusted data.

use crate::dto::RigMatch;

/// Matches listed in a [`crate::dto::RigSummary`] (§19.24.2).
pub const MAX_MATCHES: usize = 20;
/// Joint names listed per side in a [`RigMatch`] (§19.24.2).
pub const MAX_MISSING: usize = 64;
/// Signatures kept in the process-wide rig table (§19.24.2).
pub const MAX_SIGNATURES: usize = 2_000;

/// `exact` | `compatible` | `incompatible` (§19.24.2). Incompatible rigs are never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RigRelation {
    Exact,
    Compatible,
    Incompatible,
}

impl RigRelation {
    pub fn as_str(self) -> &'static str {
        match self {
            RigRelation::Exact => "exact",
            RigRelation::Compatible => "compatible",
            RigRelation::Incompatible => "incompatible",
        }
    }
}

/// The relation of joint set `a` (with `complete(a)`) to joint set `b` (§19.24.2), with the
/// `missingHere` / `missingThere` lists for a listed relation. Inputs are normalized joint names.
pub fn relate(
    _a: &[String],
    _a_complete: bool,
    _b: &[String],
    _b_complete: bool,
) -> (RigRelation, Option<RigMatch>) {
    todo!("WP-71C: §19.24.2 rig::relate")
}
