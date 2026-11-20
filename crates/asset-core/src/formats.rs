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
pub fn display_format(_ext: &str) -> Option<&'static DisplayFormat> {
    todo!("WP-72C: §19.25.1 formats::display_format")
}

/// Index media and Tier-0 kind of an asset (§19.25.1 rule): `Some` only when `ledger_media` is
/// `other` and every representation extension in `rep_exts` is the same table extension.
pub fn index_media_kind(_ledger_media: Media, _rep_exts: &[&str]) -> Option<(Media, &'static str)> {
    todo!("WP-72C: §19.25.1 formats::index_media_kind")
}
