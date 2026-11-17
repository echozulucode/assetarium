//! Validated pack-relative path. Owner: WP-11. Contract: implementation-plan §3.

use std::path::Path;

use crate::error::PathError;

/// Validated pack-relative path. Stores the on-disk spelling with `/` separators;
/// NFC applies to [`RelPath::key`] only.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(Box<str>);

impl RelPath {
    pub fn parse(s: &str) -> Result<Self, PathError> {
        todo!("WP-11")
    }
    pub fn from_fs(root: &Path, abs: &Path) -> Result<Self, PathError> {
        todo!("WP-11")
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Unicode NFC followed by `str::to_lowercase()` (§3 L4).
    pub fn key(&self) -> String {
        todo!("WP-11")
    }
    pub fn top(&self) -> Option<&str> {
        todo!("WP-11")
    }
    pub fn below_top(&self) -> &str {
        todo!("WP-11")
    }
    pub fn file_name(&self) -> &str {
        todo!("WP-11")
    }
    pub fn stem(&self) -> &str {
        todo!("WP-11")
    }
    pub fn ext_lower(&self) -> Option<String> {
        todo!("WP-11")
    }
}
