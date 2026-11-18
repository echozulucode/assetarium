//! Placeholder thumbnails (§19.3.4): a neutral tile with a media pictogram and a badge (`FBX`,
//! `WAV`, `ZIP`, `ERR`). Used for FBX-only models, sources, documents, archives and every failed
//! render. Deterministic; cached under the key `ph:<media>:<badge>`. Owner: WP-42.

use crate::Raster;

pub fn placeholder(media: &str, badge: &str, size: u32) -> Raster {
    let _ = (media, badge, size);
    todo!("WP-42")
}
