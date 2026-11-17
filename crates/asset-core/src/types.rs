//! Core types. Owner: WP-11. Contract: implementation-plan §3.

use std::fmt;
use std::str::FromStr;

use crate::error::CoreError;
use crate::relpath::RelPath;

/// BLAKE3 of the file bytes. Text form: `b3:` + 64 lowercase hex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobHash(pub [u8; 32]);

/// SHA-256, per pack (`pack.yaml` `hashes`). Manifests: 64 hex; ledgers: `sha256:` + hex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Sha256Hash(pub [u8; 32]);

/// Ledger `h`: SHA-256 only for imported releases (§3, M4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentHash {
    B3(BlobHash),
    Sha256(Sha256Hash),
}

macro_rules! string_newtype {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);
        impl $name {
            pub fn as_str(&self) -> &str { &self.0 }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.0) }
        }
        impl FromStr for $name {
            type Err = CoreError;
            fn from_str(s: &str) -> Result<Self, Self::Err> { todo!("WP-11: validate {}", s) }
        }
    };
}

string_newtype!(/// `^[a-z0-9][a-z0-9-]{1,47}$`, assigned by the user at `pack add`.
    PackId);
string_newtype!(/// `^[a-z0-9][a-z0-9-]{0,63}$` or `_root`; minted at first import (§5.4).
    SubpackId);
string_newtype!(/// Lowercased; `^[0-9a-z][0-9a-z.+_-]{0,31}$`; never parsed as semver.
    ReleaseVersion);
string_newtype!(/// `ast_` + 8 lowercase Crockford base32 characters.
    AssetId);
string_newtype!(/// `<pack>/<alias>/<name>`.
    Handle);
string_newtype!(/// Representation key: fbx | fbx-unity | gltf | glb | obj | png | wav | ... (§5.1).
    FormatId);
string_newtype!(/// Taxonomy kind, validated against taxonomy.yaml (§12).
    KindId);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRef {
    pub path: RelPath,
    pub hash: ContentHash,
    pub size: u64,
}

/// From the extension only (§5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Media {
    Model,
    Image,
    Audio,
    Font,
    Source,
    Document,
    Archive,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Representation {
    pub format: FormatId,
    pub file: FileRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompanionVia {
    Ref,
    Sibling,
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Companion {
    pub file: FileRef,
    pub via: CompanionVia,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Rect {
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
    Tile {
        col: u32,
        row: u32,
        tile_w: u32,
        tile_h: u32,
        margin: u32,
        spacing: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Active,
    Tombstoned,
}
