//! Licence file detection near a pack root (contract v5 §19.24.3). Owner: WP-71C (core-engineer).
//!
//! Read-only: the pack root and its first-level folders, regular files only, no links, at most 32
//! candidates. File text is untrusted data: it is matched against fixed rules and never followed.

use std::path::Path;

use crate::dto::LicenseDetection;

/// Candidates listed at most (§19.24.3).
pub const MAX_CANDIDATES: usize = 32;
/// Bytes of a text file read for matching (§19.24.3).
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;
/// Characters of evidence around a match (§19.24.3).
pub const MAX_EVIDENCE_CHARS: usize = 160;

/// Licence files under `root` (depth <= 1) and the SPDX id their text suggests, if unambiguous
/// (§19.24.3).
pub fn detect(_root: &Path) -> LicenseDetection {
    todo!("WP-71C: §19.24.3 license::detect")
}
