//! Roots and resolve; shared with the `pack` protocol. Owner: WP-15. Contract: implementation-plan §8.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, PathError};
use crate::relpath::RelPath;
use crate::types::PackId;

/// Pack -> canonical root, from machine-local `roots.toml`.
pub struct Roots {}

impl Roots {
    pub fn load(file: &Path) -> Result<Self, CoreError> {
        todo!("WP-15")
    }
    pub fn root(&self, pack: &PackId) -> Result<&Path, PathError> {
        todo!("WP-15")
    }
}

pub struct Resolved {
    pub path: PathBuf,
    pub exists: bool,
}

pub fn resolve(roots: &Roots, pack: &PackId, rel: &RelPath) -> Result<Resolved, PathError> {
    todo!("WP-15")
}

/// Phase 6 `pack` protocol handler (S3 contract).
pub fn serve_pack_request(
    roots: &Roots,
    origin: &str,
    req: http::Request<Vec<u8>>,
) -> http::Response<Vec<u8>> {
    todo!("Phase 6")
}
