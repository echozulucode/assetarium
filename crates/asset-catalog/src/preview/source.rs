//! Which file a thumbnail shows, and its render key (§19.3.2, §19.3.4). Owner: WP-43.

use crate::dto::AssetDetail;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewSource {
    /// glb > gltf > obj > 3ds > stl > fbx (pack-relative path of the representation, its
    /// format; `fbx` for both FBX format IDs, contract v5 §19.26.2).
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
    /// A §19.25.1 display format drawn by its own renderer (contract v5 §19.25.3): `svg`, `swf`,
    /// `dxf`, `tmx`, `tsx`, `mat` (`stl` and `3ds` are [`PreviewSource::Model`]); and `blend`
    /// (the embedded thumbnail of a `.blend`, an asset of media `source`, §19.26.3).
    Format {
        /// Lowercase extension.
        ext: String,
        path: String,
    },
    /// Sources other than `.blend`, documents, archives, other.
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

/// Model representations in preview order (contract v5 §19.25.3, §19.26.2): glb > gltf > obj >
/// 3ds > stl > fbx.
const MODEL_ORDER: [&str; 6] = ["glb", "gltf", "obj", "3ds", "stl", "fbx"];
/// Other display formats (§19.25.1), in a fixed order for the rare multi-format asset.
const FORMAT_ORDER: [&str; 6] = ["svg", "swf", "dxf", "tmx", "tsx", "mat"];

/// Formats whose render key covers fetched dependencies (`rk:`, §19.25.3, §19.26.2).
pub const DEP_FORMATS: [&str; 5] = ["tmx", "tsx", "3ds", "mat", "fbx"];

/// Formats the `raster` viewer shows through the view sizes (§19.25.5, §19.26.3).
pub const RASTER_FORMATS: [&str; 6] = ["svg", "swf", "tmx", "dxf", "mat", "blend"];

/// The FBX representation of an asset (contract v5 §19.26.2): format ID `fbx` before
/// `fbx-unity`, each by its `.fbx` extension.
fn fbx_rep(detail: &AssetDetail) -> Option<&crate::dto::RepDto> {
    let is_fbx = |r: &&crate::dto::RepDto| rep_ext(&r.path).as_deref() == Some("fbx");
    ["fbx", "fbx-unity"]
        .iter()
        .find_map(|f| detail.reps.iter().filter(is_fbx).find(|r| r.format == *f))
}

/// The lowercase extension of a representation path.
fn rep_ext(path: &str) -> Option<String> {
    asset_core::formats::ext_of(path)
}

/// A format source for an asset with a §19.25.1 representation, before the media rules
/// (contract v5 §19.25.3).
fn choose_display(detail: &AssetDetail) -> Option<PreviewSource> {
    let exts: Vec<(String, &crate::dto::RepDto)> = detail
        .reps
        .iter()
        .filter_map(|r| rep_ext(&r.path).map(|e| (e, r)))
        .collect();
    if !exts
        .iter()
        .any(|(e, _)| asset_core::formats::display_format(e).is_some())
    {
        return None;
    }
    let by_ext = |want: &str| exts.iter().find(|(e, _)| e == want).map(|(_, r)| *r);
    for f in MODEL_ORDER {
        let rep = if f == "fbx" {
            fbx_rep(detail)
        } else {
            by_ext(f)
        };
        if let Some(r) = rep {
            return Some(PreviewSource::Model {
                // glTF and OBJ keep their representation format ID (a model's texture
                // companions are keyed by it); STL, 3DS and FBX are named by extension.
                format: if matches!(f, "3ds" | "stl" | "fbx") {
                    f.to_owned()
                } else {
                    r.format.clone()
                },
                path: r.path.clone(),
            });
        }
    }
    FORMAT_ORDER.iter().find_map(|f| {
        by_ext(f).map(|r| PreviewSource::Format {
            ext: (*f).to_owned(),
            path: r.path.clone(),
        })
    })
}

/// The extension whose render key covers dependencies (§19.25.3), if the source has one.
pub fn dep_ext(source: &PreviewSource) -> Option<&str> {
    match source {
        PreviewSource::Model { format, .. } if format == "3ds" => Some("3ds"),
        PreviewSource::Model { format, .. } if format == "fbx" => Some("fbx"),
        PreviewSource::Format { ext, .. } if DEP_FORMATS.contains(&ext.as_str()) => {
            Some(ext.as_str())
        }
        _ => None,
    }
}

/// The representation path a source reads, if it reads one.
pub fn source_path(source: &PreviewSource) -> Option<&str> {
    match source {
        PreviewSource::Model { path, .. }
        | PreviewSource::Format { path, .. }
        | PreviewSource::Font { path }
        | PreviewSource::Image { path }
        | PreviewSource::Audio { path } => Some(path.as_str()),
        PreviewSource::Placeholder { .. } => None,
    }
}

/// The source is shown by the `raster` viewer (§19.25.5, §19.26.3): svg, swf, tmx, dxf, mat,
/// blend.
pub fn is_raster(source: &PreviewSource) -> bool {
    matches!(source, PreviewSource::Format { ext, .. } if RASTER_FORMATS.contains(&ext.as_str()))
}

/// `rk:` + BLAKE3(`<ext>\n` + source blob + `\n` + the resolved dependencies joined by `\n`)
/// (contract v5 §19.25.3). Each dependency is its `(uri, blob)` pair, written
/// `<uri length>:<uri>\t<blob>` (the URI is untrusted text, so its length keeps two lists from
/// writing the same bytes), sorted and without repeats, so the key is the same in any request
/// order. FE-7 L5: pairs, not a set of blobs, so swapping the contents of two dependencies
/// changes the key. With no resolved dependency the text is the same as before.
pub fn dep_key(ext: &str, source_hash: &str, deps: &[(String, String)]) -> String {
    let mut parts: Vec<String> = deps
        .iter()
        .map(|(uri, blob)| format!("{}:{uri}\t{blob}", uri.len()))
        .collect();
    parts.sort_unstable();
    parts.dedup();
    let text = format!("{ext}\n{source_hash}\n{}", parts.join("\n"));
    format!("rk:{}", blake3::hash(text.as_bytes()).to_hex())
}

/// Key revision of TMX thumbnails (contract v5 §19.26.12): `rev_key(TMX_KEY_REV, dep key)`.
pub const TMX_KEY_REV: &str = "tmx@2";

/// Key revision of DXF thumbnails (contract v5 §19.26.12): `rev_key(DXF_KEY_REV, b3 key)`.
pub const DXF_KEY_REV: &str = "dxf@2";

/// SWF failure-key revision (contract v5 §19.26.12): `<key>#swf2`, before any `#f…` or `@size`.
/// The thumbnail key itself is unchanged.
pub const SWF_FAILURE_REV: &str = "#swf2";

/// A revised render key (contract v5 §19.26.12): `"rk:" + hex(BLAKE3(tag + "\n" + inner))`.
pub fn rev_key(tag: &str, inner: &str) -> String {
    format!(
        "rk:{}",
        blake3::hash(format!("{tag}\n{inner}").as_bytes()).to_hex()
    )
}

/// The format revision of a key (contract v5 §19.26.12): TMX keys wrapped in
/// [`TMX_KEY_REV`], DXF keys in [`DXF_KEY_REV`]; every other key unchanged.
pub fn revise_key(ext: &str, key: String) -> String {
    match ext {
        "tmx" => rev_key(TMX_KEY_REV, &key),
        "dxf" => rev_key(DXF_KEY_REV, &key),
        _ => key,
    }
}

/// An OBJ's render key extended by the files its MTL maps resolve to outside its grouping
/// companions (FE-7 D2: a DOS 8.3 name such as `WOODTE~1.PNG`): `rk:` + BLAKE3(`key\n+deps\n`
/// + the `(joined key, blob)` lines of [`dep_key`]). Unchanged when there are none.
pub fn extend_key(key: &str, extra: &[(String, String)]) -> String {
    if extra.is_empty() {
        return key.to_owned();
    }
    let inner = dep_key("obj+", key, extra);
    format!(
        "rk:{}",
        blake3::hash(format!("{key}\n+deps\n{inner}").as_bytes()).to_hex()
    )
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
    if let Some(src) = choose_display(detail) {
        return src;
    }
    // A `.blend` shows its embedded thumbnail (contract v5 §19.26.3); its media stays `source`.
    if detail.media == "source" {
        if let Some(r) = detail
            .reps
            .iter()
            .find(|r| rep_ext(&r.path).as_deref() == Some("blend"))
        {
            return PreviewSource::Format {
                ext: "blend".to_owned(),
                path: r.path.clone(),
            };
        }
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
            // FBX-only (contract v5 §19.26.2): the CPU renderer, `fbx` before `fbx-unity`.
            if let Some(r) = fbx_rep(detail) {
                return PreviewSource::Model {
                    format: "fbx".to_owned(),
                    path: r.path.clone(),
                };
            }
            placeholder(first_badge())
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
        // STL and the dependency-free display formats: the source blob (§19.25.3). 3DS, TMX,
        // TSX and MAT here have no resolved dependencies (`PreviewService` passes them to
        // [`dep_key`]).
        PreviewSource::Model { format, path } if format == "stl" => rep_hash(path),
        PreviewSource::Model { format, path } if matches!(format.as_str(), "3ds" | "fbx") => {
            dep_key(format, &rep_hash(path), &[])
        }
        PreviewSource::Model { format, path } => {
            composite_key("model", &rep_hash(path), detail, format, companion_hash)
        }
        PreviewSource::Format { ext, path } if DEP_FORMATS.contains(&ext.as_str()) => {
            revise_key(ext, dep_key(ext, &rep_hash(path), &[]))
        }
        PreviewSource::Format { ext, path } => revise_key(ext, rep_hash(path)),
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
        // FBX only: the FBX renderer, keyed by its (dependency) render key (§19.26.2)
        let d = detail("model", &[("fbx-unity", "a.fbx", "b3:02")], &[]);
        let s = choose(&d);
        assert_eq!(
            s,
            PreviewSource::Model {
                format: "fbx".into(),
                path: "a.fbx".into()
            }
        );
        assert_eq!(render_key(&d, &s), dep_key("fbx", "b3:02", &[]));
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

    #[test]
    fn display_formats_choose_before_media_rules() {
        // an SVG whose index media is still `other` (before the fmt2 sync) gets its renderer
        let d = detail("other", &[("svg", "a/x.svg", "b3:5f")], &[]);
        let s = choose(&d);
        assert_eq!(
            s,
            PreviewSource::Format {
                ext: "svg".into(),
                path: "a/x.svg".into()
            }
        );
        assert!(is_raster(&s));
        assert_eq!(render_key(&d, &s), "b3:5f");
        // STL: a model, keyed by its blob; 3DS: an `rk:` key
        let d = detail("model", &[("stl", "m.STL", "b3:57")], &[]);
        let s = choose(&d);
        assert!(matches!(s, PreviewSource::Model { ref format, .. } if format == "stl"));
        assert_eq!(render_key(&d, &s), "b3:57");
        assert!(!is_raster(&s));
        let d = detail("model", &[("3ds", "m.3ds", "b3:3d")], &[]);
        let s = choose(&d);
        assert_eq!(dep_ext(&s), Some("3ds"));
        assert!(render_key(&d, &s).starts_with("rk:"));
        // glb beats 3ds and stl
        let d = detail(
            "model",
            &[("stl", "m.stl", "b3:57"), ("glb", "m.glb", "b3:0b")],
            &[],
        );
        assert!(matches!(choose(&d), PreviewSource::Model { ref format, .. } if format == "glb"));
        // TSX: a format source (sheet viewer, not raster); MAT: raster
        let d = detail("other", &[("tsx", "t.tsx", "b3:75")], &[]);
        let s = choose(&d);
        assert!(!is_raster(&s) && dep_ext(&s) == Some("tsx"));
        let d = detail("other", &[("mat", "m.mat", "b3:4a")], &[]);
        assert!(is_raster(&choose(&d)));
        // dependency keys: order-independent, change with any dependency blob
        let d = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(u, b)| ((*u).to_owned(), (*b).to_owned()))
                .collect()
        };
        let k1 = dep_key(
            "tmx",
            "b3:01",
            &d(&[("b.png", "b3:bb"), ("a.png", "b3:aa")]),
        );
        let k2 = dep_key(
            "tmx",
            "b3:01",
            &d(&[("a.png", "b3:aa"), ("b.png", "b3:bb")]),
        );
        let k3 = dep_key(
            "tmx",
            "b3:01",
            &d(&[("a.png", "b3:aa"), ("b.png", "b3:cc")]),
        );
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(
            k1,
            dep_key(
                "tsx",
                "b3:01",
                &d(&[("a.png", "b3:aa"), ("b.png", "b3:bb")])
            )
        );
        // FE-7 L5: swapping the contents of two dependencies changes the key.
        let swapped = dep_key(
            "tmx",
            "b3:01",
            &d(&[("a.png", "b3:bb"), ("b.png", "b3:aa")]),
        );
        assert_ne!(k1, swapped);
        // A repeated pair counts once; the URI length keeps `\t` in a URI from colliding.
        assert_eq!(
            k1,
            dep_key(
                "tmx",
                "b3:01",
                &d(&[("a.png", "b3:aa"), ("b.png", "b3:bb"), ("a.png", "b3:aa")])
            )
        );
        assert_ne!(
            dep_key("tmx", "b3:01", &d(&[("a\tb3:x", "b3:y")])),
            dep_key("tmx", "b3:01", &d(&[("a", "b3:x\tb3:y")]))
        );
        // No resolved dependency: the key text is unchanged from WP-72 (no re-render).
        let empty = format!("rk:{}", blake3::hash("tmx\nb3:01\n".as_bytes()).to_hex());
        assert_eq!(dep_key("tmx", "b3:01", &[]), empty);
    }
}
