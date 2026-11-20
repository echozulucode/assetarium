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

const IMAGE_ORDER: [&str; 7] = ["png", "webp", "jpg", "jpeg", "gif", "bmp", "tga"];
const AUDIO_ORDER: [&str; 4] = ["wav", "ogg", "flac", "mp3"];
const FONT_ORDER: [&str; 3] = ["ttf", "otf", "fnt"];

/// Placeholder badge for a format name: `fbx-unity` -> `FBX`, at most 5 characters of A-Z0-9.
fn badge_of(format: &str) -> String {
    let b: String = format
        .split('-')
        .next()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(5)
        .collect::<String>()
        .to_ascii_uppercase();
    if b.is_empty() {
        "?".to_owned()
    } else {
        b
    }
}

/// Choose from an asset's representations (tombstoned assets: placeholder).
pub fn choose(detail: &AssetDetail) -> PreviewSource {
    let first_badge = || {
        detail
            .reps
            .iter()
            .map(|r| r.format.as_str())
            .min()
            .map_or_else(|| "?".to_owned(), badge_of)
    };
    let placeholder = |badge: String| PreviewSource::Placeholder {
        media: detail.media.clone(),
        badge,
    };
    if detail.status == "tombstoned" || detail.reps.is_empty() {
        return placeholder(first_badge());
    }
    let rep = |f: &str| detail.reps.iter().find(|r| r.format == f);
    let pick = |order: &[&str]| order.iter().find_map(|f| rep(f));
    match detail.media.as_str() {
        "model" => {
            if let Some(r) = pick(&["glb", "gltf", "obj"]) {
                return PreviewSource::Model {
                    format: r.format.clone(),
                    path: r.path.clone(),
                };
            }
            // FBX-only (and anything else): the format badge, not rendered in v5.
            placeholder(
                rep("fbx")
                    .or_else(|| rep("fbx-unity"))
                    .map(|r| badge_of(&r.format))
                    .unwrap_or_else(first_badge),
            )
        }
        "image" => pick(&IMAGE_ORDER).map_or_else(
            || placeholder(first_badge()),
            |r| PreviewSource::Image {
                path: r.path.clone(),
            },
        ),
        "audio" => pick(&AUDIO_ORDER).map_or_else(
            || placeholder(first_badge()),
            |r| PreviewSource::Audio {
                path: r.path.clone(),
            },
        ),
        "font" => pick(&FONT_ORDER).map_or_else(
            || placeholder(first_badge()),
            |r| PreviewSource::Font {
                path: r.path.clone(),
            },
        ),
        _ => placeholder(first_badge()),
    }
}

/// Render key: `b3:<hex>` of the source file for single-file sources; for models
/// `rk:` + BLAKE3("model\n" + source blob + "\n" + sorted companion blobs joined by "\n");
/// `ph:<media>:<badge>` for placeholders.
///
/// `AssetDetail` carries no companion hashes, so here a companion contributes its path text
/// instead; [`PreviewService`](super::PreviewService) uses [`render_key_with`] with the real
/// hashes, so a changed texture re-renders.
pub fn render_key(detail: &AssetDetail, source: &PreviewSource) -> String {
    render_key_with(detail, source, &|_| None)
}

/// [`render_key`] with `companion_hash(path)` giving the `b3:` hash of a companion file.
pub(crate) fn render_key_with(
    detail: &AssetDetail,
    source: &PreviewSource,
    companion_hash: &dyn Fn(&str) -> Option<String>,
) -> String {
    let rep_hash = |path: &str| {
        detail
            .reps
            .iter()
            .find(|r| r.path == path)
            .map(|r| r.hash.clone())
            .unwrap_or_default()
    };
    match source {
        PreviewSource::Placeholder { media, badge } => format!("ph:{media}:{badge}"),
        PreviewSource::Image { path } | PreviewSource::Audio { path } => rep_hash(path),
        PreviewSource::Font { path } => {
            // A BMFont `.fnt` shows its page image: the key covers the page files too, so a
            // changed page re-renders (FE-4 M5). TrueType and OpenType are single files.
            let format = detail
                .reps
                .iter()
                .find(|r| r.path == *path)
                .map(|r| r.format.as_str());
            match format {
                Some("fnt") => {
                    composite_key("font", &rep_hash(path), detail, "fnt", companion_hash)
                }
                _ => rep_hash(path),
            }
        }
        PreviewSource::Model { format, path } => {
            composite_key("model", &rep_hash(path), detail, format, companion_hash)
        }
    }
}

/// `rk:` + BLAKE3(`<tag>\n` + source blob + `\n` + sorted companion blobs joined by `\n`).
fn composite_key(
    tag: &str,
    source_hash: &str,
    detail: &AssetDetail,
    format: &str,
    companion_hash: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut parts: Vec<String> = detail
        .companions
        .get(format)
        .into_iter()
        .flatten()
        .map(|c| companion_hash(&c.path).unwrap_or_else(|| format!("path:{}", c.path)))
        .collect();
    parts.sort();
    let text = format!("{tag}\n{source_hash}\n{}", parts.join("\n"));
    format!("rk:{}", blake3::hash(text.as_bytes()).to_hex())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{CompanionDto, RepDto};

    fn detail(media: &str, reps: &[(&str, &str, &str)], comps: &[(&str, &str)]) -> AssetDetail {
        let mut companions = std::collections::BTreeMap::new();
        for (f, p) in comps {
            companions
                .entry((*f).to_owned())
                .or_insert_with(Vec::new)
                .push(CompanionDto {
                    path: (*p).to_owned(),
                    via: "ref".into(),
                });
        }
        AssetDetail {
            id: "ast_aaaaaaaa".into(),
            handle: "pk/a".into(),
            redirected_from: None,
            name: "a".into(),
            kind: "x".into(),
            media: media.into(),
            category: None,
            pack: "pk".into(),
            subpack: None,
            license: None,
            status: "active".into(),
            first_seen: String::new(),
            last_seen: String::new(),
            changed_in: None,
            reps: reps
                .iter()
                .map(|(f, p, h)| RepDto {
                    format: (*f).into(),
                    path: (*p).into(),
                    size: Some(1),
                    hash: (*h).into(),
                })
                .collect(),
            companions,
            companions_truncated: false,
            tags: vec![],
            facets: Default::default(),
            kits: vec![],
            analysis: None,
            rig: None,
        }
    }

    #[test]
    fn render_key_rules() {
        // a single image: its own hash
        let d = detail("image", &[("png", "a.png", "b3:aa")], &[]);
        let s = choose(&d);
        assert_eq!(render_key(&d, &s), "b3:aa");
        // a model: rk:, and a changed texture changes it
        let d = detail(
            "model",
            &[("gltf", "a.gltf", "b3:01"), ("fbx", "a.fbx", "b3:02")],
            &[("gltf", "a.png")],
        );
        let s = choose(&d);
        assert!(matches!(s, PreviewSource::Model { ref format, .. } if format == "gltf"));
        let k1 = render_key_with(&d, &s, &|_| Some("b3:t1".into()));
        let k2 = render_key_with(&d, &s, &|_| Some("b3:t2".into()));
        assert!(k1.starts_with("rk:") && k1 != k2);
        assert_eq!(k1, render_key_with(&d, &s, &|_| Some("b3:t1".into())));
        // glb beats gltf
        let d = detail(
            "model",
            &[("gltf", "a.gltf", "b3:01"), ("glb", "a.glb", "b3:03")],
            &[],
        );
        assert!(matches!(choose(&d), PreviewSource::Model { ref format, .. } if format == "glb"));
        // FBX only: a placeholder keyed by media and badge
        let d = detail("model", &[("fbx-unity", "a.fbx", "b3:02")], &[]);
        let s = choose(&d);
        assert_eq!(render_key(&d, &s), "ph:model:FBX");
        // a BMFont: keyed by the descriptor and its page, so a changed page re-renders
        let d = detail("font", &[("fnt", "f.fnt", "b3:0f")], &[("fnt", "f_0.png")]);
        let s = choose(&d);
        assert!(matches!(s, PreviewSource::Font { .. }));
        let k1 = render_key_with(&d, &s, &|_| Some("b3:p1".into()));
        let k2 = render_key_with(&d, &s, &|_| Some("b3:p2".into()));
        assert!(k1.starts_with("rk:") && k1 != k2);
        // a TrueType font stays a plain content key
        let d = detail("font", &[("ttf", "f.ttf", "b3:0e")], &[]);
        assert_eq!(render_key(&d, &choose(&d)), "b3:0e");
        // tombstoned: a placeholder
        let mut d = detail("image", &[("png", "a.png", "b3:aa")], &[]);
        d.status = "tombstoned".into();
        assert!(matches!(choose(&d), PreviewSource::Placeholder { .. }));
    }
}
