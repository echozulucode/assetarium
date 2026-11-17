//! Validated pack-relative path. Owner: WP-11. Contract: implementation-plan §3.

use std::fmt;
use std::path::{Component, Path};
use std::str::FromStr;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use unicode_normalization::UnicodeNormalization;

use crate::error::PathError;

const MAX_SEGMENT_UTF16: usize = 255;
const MAX_PATH_UTF16: usize = 1024;

/// Windows device names (stem before the first `.`, case-insensitive).
const DEVICE_NAMES: [&str; 28] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// Validated pack-relative path. Stores the on-disk spelling with `/` separators;
/// NFC applies to [`RelPath::key`] only.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(Box<str>);

fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

fn check_segment(seg: &str) -> Result<(), PathError> {
    if seg.is_empty() {
        return Err(PathError::EmptySegment);
    }
    if seg == "." || seg == ".." {
        return Err(PathError::DotSegment);
    }
    for c in seg.chars() {
        match c {
            '\\' => return Err(PathError::Backslash),
            ':' => return Err(PathError::Colon),
            '\0' => return Err(PathError::Nul),
            c if (c as u32) < 0x20 => return Err(PathError::Control),
            '<' | '>' | '"' | '|' | '?' | '*' => return Err(PathError::Reserved(c)),
            _ => {}
        }
    }
    if seg.ends_with('.') || seg.ends_with(' ') {
        return Err(PathError::TrailingDotOrSpace);
    }
    let stem = seg.split('.').next().unwrap_or(seg);
    let upper = stem.to_ascii_uppercase();
    if DEVICE_NAMES.contains(&upper.as_str()) {
        return Err(PathError::DeviceName(stem.to_owned()));
    }
    if utf16_len(seg) > MAX_SEGMENT_UTF16 {
        return Err(PathError::TooLong);
    }
    Ok(())
}

impl RelPath {
    pub fn parse(s: &str) -> Result<Self, PathError> {
        if s.is_empty() {
            return Err(PathError::Empty);
        }
        if s.starts_with('/') {
            return Err(PathError::Absolute);
        }
        // Cheap bound first: a path over the limit never needs a per-character scan.
        if utf16_len(s) > MAX_PATH_UTF16 {
            return Err(PathError::TooLong);
        }
        for seg in s.split('/') {
            check_segment(seg)?;
        }
        Ok(Self(s.into()))
    }
    pub fn from_fs(root: &Path, abs: &Path) -> Result<Self, PathError> {
        let rel = abs.strip_prefix(root).map_err(|_| PathError::OutsideRoot)?;
        let mut parts: Vec<&str> = Vec::new();
        for c in rel.components() {
            match c {
                Component::Normal(os) => parts.push(os.to_str().ok_or(PathError::NotUtf8)?),
                Component::CurDir => {}
                Component::ParentDir => return Err(PathError::DotSegment),
                Component::RootDir | Component::Prefix(_) => return Err(PathError::Absolute),
            }
        }
        Self::parse(&parts.join("/"))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Unicode NFC followed by `str::to_lowercase()` (§3 L4).
    pub fn key(&self) -> String {
        self.0.nfc().collect::<String>().to_lowercase()
    }
    /// First segment, or `None` for a root-level file.
    pub fn top(&self) -> Option<&str> {
        self.0.split_once('/').map(|(t, _)| t)
    }
    /// Everything after the first segment; the whole path for a root-level file.
    pub fn below_top(&self) -> &str {
        self.0.split_once('/').map_or(&self.0, |(_, rest)| rest)
    }
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }
    /// File name without its last extension; `.gitkeep` has no extension.
    pub fn stem(&self) -> &str {
        let n = self.file_name();
        match n.rfind('.') {
            Some(i) if i > 0 => &n[..i],
            _ => n,
        }
    }
    pub fn ext_lower(&self) -> Option<String> {
        let n = self.file_name();
        match n.rfind('.') {
            Some(i) if i > 0 => Some(n[i + 1..].to_lowercase()),
            _ => None,
        }
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl FromStr for RelPath {
    type Err = PathError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}
impl Serialize for RelPath {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for RelPath {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).map_err(D::Error::custom)
    }
}
