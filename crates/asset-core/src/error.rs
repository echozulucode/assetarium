//! Error types. Owner: WP-11. Contract: implementation-plan §3 (Errors).

use std::io;

use crate::types::{AssetId, BlobHash, PackId};

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("empty path")]
    Empty,
    #[error("absolute path")]
    Absolute,
    #[error("empty path segment")]
    EmptySegment,
    #[error("'.' or '..' segment")]
    DotSegment,
    #[error("backslash in path")]
    Backslash,
    #[error("':' in path")]
    Colon,
    #[error("NUL in path")]
    Nul,
    #[error("control character in path")]
    Control,
    #[error("reserved character {0:?} in path")]
    Reserved(char),
    #[error("segment ends with '.' or space")]
    TrailingDotOrSpace,
    #[error("Windows device name {0}")]
    DeviceName(String),
    #[error("path too long")]
    TooLong,
    #[error("name is not UTF-8")]
    NotUtf8,
    #[error("path escapes its pack root")]
    OutsideRoot,
    #[error("unknown pack {0}")]
    UnknownPack(PackId),
    #[error("root of pack {0} is missing")]
    RootMissing(PackId),
}

#[derive(Debug, thiserror::Error)]
pub enum GuardError {
    #[error("ledger missing for pack {0}")]
    LedgerMissing(PackId),
    #[error("ledger changed on disk since it was read")]
    LedgerChanged { expected: BlobHash, found: BlobHash },
    #[error("file changed on disk since it was read: {0}")]
    FileChanged(String),
    #[error("asset ID {0} would be dropped from the ledger")]
    IdDropped(AssetId),
    #[error("asset ID {0} assigned to two assets")]
    IdOnTwoAssets(AssetId),
    #[error("asset ID {0} collides with an existing ID")]
    IdCollision(AssetId),
    #[error("handle {0} was already issued")]
    HandleReissued(String),
    #[error("{file} has format {found}, this build supports {supported}")]
    NewerFormat {
        file: String,
        found: u32,
        supported: u32,
    },
    #[error("report is stale: {input} changed")]
    StaleReport { input: &'static str },
    #[error("the two manifests share no hash algorithm")]
    NoCommonHash,
    #[error("manifest incomplete: {0} files unreadable")]
    IncompleteManifest(usize),
    #[error("release {version} is older than the current release")]
    OlderRelease { version: String },
    #[error("tombstones not accepted for sub-packs {0:?}")]
    TombstonesNotAccepted(Vec<String>),
    #[error("catalog is locked by another writer")]
    Locked,
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Path(#[from] PathError),
    #[error(transparent)]
    Guard(#[from] GuardError),
    #[error("{file}:{line}: {msg}")]
    Manifest {
        file: String,
        line: usize,
        msg: String,
    },
    #[error("{file}: {msg}")]
    Yaml { file: String, msg: String },
    #[error("{file}: {msg}")]
    Toml { file: String, msg: String },
    #[error("query: {0}")]
    Query(String),
    #[error("limit: {0}")]
    Limit(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("{0}")]
    Other(String),
}

impl CoreError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        CoreError::Invalid(msg.into())
    }
    pub fn other(msg: impl Into<String>) -> Self {
        CoreError::Other(msg.into())
    }
}
