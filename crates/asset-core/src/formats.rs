//! Display formats (contract v5 §19.25.1): index media and Tier-0 kind for extensions whose
//! ledger/grouping media is `other`. Owner: WP-72C (core-engineer).
//!
//! Index-only: grouping media (`manifest::media_for_ext`), manifest `k`, the ledger and IDs do not
//! change. The index takes media and kind from this table only when the ledger media is `other`
//! and every representation of the asset has the same extension, which is in the table.

use crate::types::Media;

/// One row of the §19.25.1 table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayFormat {
    /// Lowercase extension.
    pub ext: &'static str,
    /// Index media.
    pub media: Media,
    /// Tier-0 kind.
    pub kind: &'static str,
    /// Analyzer name (`asset_analyze::analyzer_for`).
    pub analyzer: &'static str,
}

/// The §19.25.1 table, in contract order.
pub const DISPLAY_FORMATS: [DisplayFormat; 8] = [
    DisplayFormat {
        ext: "svg",
        media: Media::Image,
        kind: "vector",
        analyzer: "svg",
    },
    DisplayFormat {
        ext: "swf",
        media: Media::Image,
        kind: "vector",
        analyzer: "swf",
    },
    DisplayFormat {
        ext: "stl",
        media: Media::Model,
        kind: "model",
        analyzer: "stl",
    },
    DisplayFormat {
        ext: "3ds",
        media: Media::Model,
        kind: "model",
        analyzer: "3ds",
    },
    DisplayFormat {
        ext: "dxf",
        media: Media::Image,
        kind: "drawing",
        analyzer: "dxf",
    },
    DisplayFormat {
        ext: "tmx",
        media: Media::Other,
        kind: "tilemap",
        analyzer: "tiled",
    },
    DisplayFormat {
        ext: "tsx",
        media: Media::Other,
        kind: "tileset",
        analyzer: "tiled",
    },
    DisplayFormat {
        ext: "mat",
        media: Media::Other,
        kind: "material",
        analyzer: "unitymat",
    },
];

/// The table row for a (case-insensitive) extension, if any (§19.25.1).
pub fn display_format(ext: &str) -> Option<&'static DisplayFormat> {
    let ext = ext.trim();
    DISPLAY_FORMATS
        .iter()
        .find(|f| f.ext.eq_ignore_ascii_case(ext))
}

/// Index media and Tier-0 kind of an asset (§19.25.1 rule): `Some` only when `ledger_media` is
/// `other` and every representation extension in `rep_exts` is the same table extension.
pub fn index_media_kind(ledger_media: Media, rep_exts: &[&str]) -> Option<(Media, &'static str)> {
    if ledger_media != Media::Other {
        return None;
    }
    let (first, rest) = rep_exts.split_first()?;
    let row = display_format(first)?;
    rest.iter()
        .all(|e| e.trim().eq_ignore_ascii_case(row.ext))
        .then_some((row.media, row.kind))
}

/// The lowercase extension of a pack-relative path (after the last `.` of the last segment).
pub fn ext_of(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Built-in Tier-0 kinds of the display formats (§19.25.1, §12.1): `(name, media, parent)`.
/// Always present, merged into any taxonomy at load.
pub const BUILTIN_KINDS: [(&str, &str, Option<&str>); 5] = [
    ("vector", "image", Some("image")),
    ("drawing", "image", Some("image")),
    ("tilemap", "other", None),
    ("tileset", "other", None),
    ("material", "other", None),
];

/// Sort format IDs as every listing does (§19.25.6): by lowercase form, then byte order.
pub fn sort_formats(v: &mut [String]) {
    v.sort_by(|a, b| format_order(a, b));
}

/// The §19.25.6 order of two format IDs.
pub fn format_order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.as_bytes().cmp(b.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rule() {
        assert_eq!(display_format("SVG").map(|f| f.kind), Some("vector"));
        assert!(display_format("png").is_none());
        assert_eq!(
            index_media_kind(Media::Other, &["stl"]),
            Some((Media::Model, "model"))
        );
        assert_eq!(
            index_media_kind(Media::Other, &["tmx", "TMX"]),
            Some((Media::Other, "tilemap"))
        );
        // mixed extensions, a non-table extension or a non-`other` ledger media: no change
        assert_eq!(index_media_kind(Media::Other, &["svg", "png"]), None);
        assert_eq!(index_media_kind(Media::Other, &["svg", "swf"]), None);
        assert_eq!(index_media_kind(Media::Other, &["xyz"]), None);
        assert_eq!(index_media_kind(Media::Other, &[]), None);
        assert_eq!(index_media_kind(Media::Image, &["svg"]), None);
        assert_eq!(ext_of("a/b.Svg").as_deref(), Some("svg"));
        assert_eq!(ext_of("a/.svg"), None);
        let mut v: Vec<String> = ["png", "FBX", "fbx", "glb", "Obj"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        sort_formats(&mut v);
        assert_eq!(v, ["FBX", "fbx", "glb", "Obj", "png"]);
    }
}
