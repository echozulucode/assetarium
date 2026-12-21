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

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

fn invalid(what: &str, s: &str) -> CoreError {
    // Bound the echoed input: it is untrusted and may be huge.
    let shown: String = s.chars().take(64).collect();
    CoreError::Invalid(format!("invalid {what}: {shown:?}"))
}

fn is_lc_alnum(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit()
}

/// `^[a-z0-9][<tail>]{0,max_tail}$` where `tail` is `[a-z0-9]` plus `extra`.
fn lc_ident(s: &str, extra: &[char], max_tail: usize) -> bool {
    let mut it = s.chars();
    match it.next() {
        Some(c) if is_lc_alnum(c) => {}
        _ => return false,
    }
    let mut n = 0usize;
    for c in it {
        n += 1;
        if n > max_tail || !(is_lc_alnum(c) || extra.contains(&c)) {
            return false;
        }
    }
    true
}

macro_rules! impl_serde_via_str {
    ($name:ident) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                s.parse().map_err(D::Error::custom)
            }
        }
    };
}

macro_rules! string_newtype {
    ($(#[$m:meta])* $name:ident, $what:literal, $norm:expr, $valid:expr) => {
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
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let norm: fn(&str) -> String = $norm;
                let valid: fn(&str) -> bool = $valid;
                let v = norm(s);
                if valid(&v) { Ok(Self(v)) } else { Err(invalid($what, s)) }
            }
        }
        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str { &self.0 }
        }
        impl_serde_via_str!($name);
    };
}

fn keep(s: &str) -> String {
    s.to_owned()
}

/// Windows device names (`con`, `nul`, `com1`, ...) in any case, with or without an extension-like
/// suffix after the first `.` (`con.1` names the console too). Pack and release names become folder
/// and file names (`packs/<id>/`, `releases/<v>.manifest.ndjson`), so they must not be one.
fn is_device_name(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or(s).to_ascii_lowercase();
    match stem.as_str() {
        "con" | "prn" | "aux" | "nul" => true,
        t => {
            t.len() == 4
                && (t.starts_with("com") || t.starts_with("lpt"))
                && matches!(t.as_bytes()[3], b'1'..=b'9')
        }
    }
}

string_newtype!(/// `^[a-z0-9][a-z0-9-]{1,47}$`, assigned by the user at `pack add`; not a Windows device name.
    PackId, "pack id", keep, |s| lc_ident(s, &['-'], 47) && s.len() >= 2 && !is_device_name(s));
string_newtype!(/// `^[a-z0-9][a-z0-9-]{0,63}$` or `_root`; minted at first import (§5.4).
    SubpackId, "sub-pack id", keep, |s| s == "_root" || lc_ident(s, &['-'], 63));
string_newtype!(/// Lowercased; `^[0-9a-z][0-9a-z.+_-]{0,31}$`; never parsed as semver; not a Windows device name
    /// (`con`, `com1`, `con.1`, ...); never ends with `.` (Windows drops it, so `1.` and `1` would
    /// share a folder and a file name).
    ReleaseVersion, "release version", |s| s.to_ascii_lowercase(), |s| lc_ident(s, &['.', '+', '_', '-'], 31) && !is_device_name(s) && !s.ends_with('.'));
string_newtype!(/// `ast_` + 8 lowercase Crockford base32 characters.
    AssetId, "asset id", keep, |s| s.strip_prefix("ast_").is_some_and(|r| r.len() == 8 && r.bytes().all(crate::id::is_crockford)));
string_newtype!(/// `<pack>/<alias>/<name>`.
    Handle, "handle", keep, handle_valid);
// Not fixed by §3 beyond examples (fbx, fbx-unity, glb, ...): lowercase, <= 32 chars.
string_newtype!(/// Representation key: fbx | fbx-unity | gltf | glb | obj | png | wav | ... (§5.1)
    FormatId, "format id", keep, |s| lc_ident(s, &['-', '_', '+', '.'], 31));
// Not fixed by §3 beyond "taxonomy kind" (§12.1 uses lowercase words): `^[a-z][a-z0-9_-]{0,31}$`.
string_newtype!(/// Taxonomy kind, validated against taxonomy.yaml (§12).
    KindId, "kind id", keep, |s| s.starts_with(|c: char| c.is_ascii_lowercase()) && lc_ident(s, &['-', '_'], 31));

/// `^[a-z0-9-]+/[a-z0-9-]+/[a-z0-9_.-]{1,96}$`
fn handle_valid(s: &str) -> bool {
    let mut it = s.split('/');
    let (Some(p), Some(a), Some(n), None) = (it.next(), it.next(), it.next(), it.next()) else {
        return false;
    };
    let part = |x: &str| !x.is_empty() && x.chars().all(|c| is_lc_alnum(c) || c == '-');
    part(p)
        && part(a)
        && (1..=96).contains(&n.len())
        && n.chars()
            .all(|c| is_lc_alnum(c) || matches!(c, '_' | '.' | '-'))
}

impl Handle {
    /// Build `<pack>/<alias>/<name>`, validating the whole string.
    pub fn new(pack: &PackId, alias: &str, name: &str) -> Result<Self, CoreError> {
        format!("{pack}/{alias}/{name}").parse()
    }
    pub fn pack(&self) -> &str {
        self.0.split('/').next().unwrap_or("")
    }
    pub fn alias(&self) -> &str {
        self.0.split('/').nth(1).unwrap_or("")
    }
    pub fn name(&self) -> &str {
        self.0.split('/').nth(2).unwrap_or("")
    }
}

impl AssetId {
    /// Caller guarantees the form (used by the minter, which only emits valid IDs).
    pub(crate) fn from_valid(s: String) -> Self {
        debug_assert!(s.parse::<AssetId>().is_ok());
        Self(s)
    }
    /// The last 4 characters, used for the empty-name handle fallback.
    pub fn suffix4(&self) -> &str {
        &self.0[self.0.len() - 4..]
    }
}

fn hex_decode32(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let nib = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = nib(b[2 * i])? << 4 | nib(b[2 * i + 1])?;
    }
    Some(out)
}

fn hex_encode(b: &[u8; 32]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for &x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

impl BlobHash {
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }
    pub fn from_hasher(h: blake3::Hasher) -> Self {
        Self(*h.finalize().as_bytes())
    }
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
    /// 64 lowercase hex, no prefix.
    pub fn to_hex(&self) -> String {
        hex_encode(&self.0)
    }
    pub fn from_hex(s: &str) -> Result<Self, CoreError> {
        hex_decode32(s)
            .map(Self)
            .ok_or_else(|| invalid("blake3 hex", s))
    }
}
impl fmt::Display for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b3:{}", self.to_hex())
    }
}
impl FromStr for BlobHash {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.strip_prefix("b3:")
            .and_then(hex_decode32)
            .map(Self)
            .ok_or_else(|| invalid("blob hash", s))
    }
}
impl_serde_via_str!(BlobHash);

impl Sha256Hash {
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
    /// Manifest form: 64 lowercase hex, no prefix.
    pub fn to_hex(&self) -> String {
        hex_encode(&self.0)
    }
    /// Manifest form parser: 64 lowercase hex, no prefix.
    pub fn from_hex(s: &str) -> Result<Self, CoreError> {
        hex_decode32(s)
            .map(Self)
            .ok_or_else(|| invalid("sha256 hex", s))
    }
    /// Ledger form: `sha256:` + hex.
    pub fn to_ledger(&self) -> String {
        format!("sha256:{}", self.to_hex())
    }
    pub fn from_ledger(s: &str) -> Result<Self, CoreError> {
        s.strip_prefix("sha256:")
            .and_then(hex_decode32)
            .map(Self)
            .ok_or_else(|| invalid("sha256 hash", s))
    }
}
/// `Display`, `FromStr` and serde use the ledger form (`sha256:` + hex); use
/// [`Sha256Hash::to_hex`] / [`Sha256Hash::from_hex`] for manifests.
impl fmt::Display for Sha256Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha256:{}", self.to_hex())
    }
}
impl FromStr for Sha256Hash {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_ledger(s)
    }
}
impl_serde_via_str!(Sha256Hash);

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContentHash::B3(h) => h.fmt(f),
            ContentHash::Sha256(h) => h.fmt(f),
        }
    }
}
impl FromStr for ContentHash {
    type Err = CoreError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.starts_with("b3:") {
            s.parse().map(ContentHash::B3)
        } else if s.starts_with("sha256:") {
            s.parse().map(ContentHash::Sha256)
        } else {
            Err(invalid("content hash", s))
        }
    }
}
impl_serde_via_str!(ContentHash);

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

/// Release keys of releases added without a version (contract v5 §19.27.4): `0+YYYYMMDD`, then
/// `0+YYYYMMDD.2`, `.3`, … when the key is taken. Reserved: a typed version of this form is refused.
impl ReleaseVersion {
    /// The key names a release that has no version.
    pub fn is_unversioned(&self) -> bool {
        is_unversioned_key(self.as_str())
    }

    /// The key for a release without a version added on `date` (`YYYY-MM-DD…`), the first one
    /// for which `taken` is false.
    pub fn unversioned(date: &str, taken: impl Fn(&str) -> bool) -> Result<Self, CoreError> {
        let day: String = date.chars().filter(char::is_ascii_digit).take(8).collect();
        if day.len() != 8 {
            return Err(CoreError::invalid(format!(
                "date {date:?} is not YYYY-MM-DD"
            )));
        }
        let base = format!("0+{day}");
        let mut key = base.clone();
        let mut n = 1u32;
        while taken(&key) {
            n += 1;
            key = format!("{base}.{n}");
        }
        key.parse()
    }
}

/// `^0\+\d{8}(\.\d+)?$` (§19.27.4).
pub fn is_unversioned_key(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("0+") else {
        return false;
    };
    let (day, seq) = match rest.split_once('.') {
        Some((d, n)) => (d, Some(n)),
        None => (rest, None),
    };
    day.len() == 8
        && day.bytes().all(|b| b.is_ascii_digit())
        && seq.is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// How a release is shown to people (§19.27.4): the version itself, or `no version · added
/// YYYY-MM-DD` for the key of a release without one.
pub fn release_label(release: &str) -> String {
    if is_unversioned_key(release) {
        let d = &release[2..10];
        format!("no version · added {}-{}-{}", &d[..4], &d[4..6], &d[6..8])
    } else {
        release.to_owned()
    }
}

#[cfg(test)]
mod unversioned_tests {
    use super::*;

    #[test]
    fn keys_are_recognized_and_generated_in_order() {
        assert!(is_unversioned_key("0+20261221"));
        assert!(is_unversioned_key("0+20261221.2"));
        assert!(!is_unversioned_key("0+2026122"));
        assert!(!is_unversioned_key("0+20261221."));
        assert!(!is_unversioned_key("1.0.0"));
        assert!(!is_unversioned_key("0.20261221"));
        let k = ReleaseVersion::unversioned("2026-12-21T10:00:00Z", |_| false).unwrap();
        assert_eq!(k.as_str(), "0+20261221");
        assert!(k.is_unversioned());
        let k2 =
            ReleaseVersion::unversioned("2026-12-21", |k| k == "0+20261221" || k == "0+20261221.2")
                .unwrap();
        assert_eq!(k2.as_str(), "0+20261221.3");
        assert_eq!(
            release_label("0+20261221.2"),
            "no version · added 2026-12-21"
        );
        assert_eq!(release_label("6.1.0"), "6.1.0");
    }
}
