//! Which file a thumbnail shows, and its render key (§19.3.2, §19.3.4). Owner: WP-43.

use crate::dto::AssetDetail;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewSource {
    /// glb > gltf > obj (pack-relative path of the representation, its format).
    Model {
        format: String,
        path: String,
    },
    Image {
        path: String,
    },
    Audio {
        path: String,
    },
    Font {
        path: String,
    },
    /// FBX-only models, sources, documents, archives, other.
    Placeholder {
        media: String,
        badge: String,
    },
}

/// Choose from an asset's representations (tombstoned assets: placeholder).
pub fn choose(detail: &AssetDetail) -> PreviewSource {
    let _ = detail;
    todo!("WP-43")
}

/// Render key: `b3:<hex>` of the source file for single-file sources; for models
/// `rk:` + BLAKE3("model\n" + source blob + "\n" + sorted companion blobs joined by "\n");
/// `ph:<media>:<badge>` for placeholders.
pub fn render_key(detail: &AssetDetail, source: &PreviewSource) -> String {
    let _ = (detail, source);
    todo!("WP-43")
}
