//! Unity YAML materials (contract v5 §19.25.2): shader, keywords, colours, floats and texture
//! references (`unity-guid:<32 hex>`), old and new property layouts. Not a Unity material ->
//! `failed`, `not_unity_material`.
//! Owner: WP-72A (analyzer-engineer). Pure over bytes; limits checked before allocating.

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::tds::DepRef;
use crate::{AnalysisEnvelope, AnalysisStatus, Fetch, IndexFacts, Limits};

/// The parser shared with `asset-render` (`material::render_unity_mat`).
#[allow(dead_code)]
#[path = "parse/unitymat.rs"]
pub(crate) mod parse;

/// The §19.25.2 `unitymat` facts shape (read by the app's MAT property table).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UnityMatFacts {
    pub name: String,
    pub shader: ShaderRef,
    pub keywords: Vec<String>,
    pub colors: Vec<ColorProp>,
    pub floats: Vec<FloatProp>,
    pub textures: Vec<TextureProp>,
    pub deps: Vec<DepRef>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShaderRef {
    #[serde(rename = "fileID")]
    pub file_id: Option<i64>,
    pub guid: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ColorProp {
    pub name: String,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FloatProp {
    pub name: String,
    pub value: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextureProp {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
    #[serde(rename = "fileID", default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<i64>,
    pub found: bool,
    pub scale: [f32; 2],
    pub offset: [f32; 2],
}

/// Facts of a Unity `.mat` file (§19.25.2); texture `found` flags come from `fetch`.
pub fn analyze_unity_mat(bytes: &[u8], fetch: Fetch<'_>, _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::UNITYMAT;
    let m = match parse::parse(bytes) {
        Ok(m) => m,
        Err(e) => return crate::failed("unitymat", v, e),
    };
    // Every referenced texture is looked up once (for `found`); `deps` lists the one the swatch
    // uses (the albedo texture), which is what the render key covers.
    let looked: Vec<(String, bool)> = parse::all_texture_uris(&m)
        .into_iter()
        .map(|u| {
            let ok = fetch(&u).is_ok();
            (u, ok)
        })
        .collect();
    let found_uri = |u: &str| looked.iter().any(|(x, ok)| x == u && *ok);
    let deps: Vec<DepRef> = parse::texture_uris(&m)
        .into_iter()
        .map(|u| DepRef {
            found: found_uri(&u),
            uri: u,
        })
        .collect();
    let found = |g: &Option<String>| g.as_ref().is_some_and(|g| found_uri(&parse::guid_uri(g)));
    let facts = UnityMatFacts {
        name: m.name.clone(),
        shader: ShaderRef {
            file_id: m.shader_file_id,
            guid: m.shader_guid.clone(),
        },
        keywords: m.keywords.clone(),
        colors: m
            .colors
            .iter()
            .map(|(n, c)| ColorProp {
                name: n.clone(),
                r: c[0],
                g: c[1],
                b: c[2],
                a: c[3],
            })
            .collect(),
        floats: m
            .floats
            .iter()
            .map(|(n, v)| FloatProp {
                name: n.clone(),
                value: *v,
            })
            .collect(),
        textures: m
            .textures
            .iter()
            .map(|t| TextureProp {
                name: t.name.clone(),
                guid: t.guid.clone(),
                file_id: t.file_id,
                found: found(&t.guid),
                scale: t.scale,
                offset: t.offset,
            })
            .collect(),
        truncated: m.truncated,
        deps,
    };
    let (status, reason) = if m.truncated {
        (AnalysisStatus::Partial, Some("limit:properties".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    envelope("unitymat", v, status, reason, IndexFacts::default(), &facts)
}

/// Texture URIs the renderer will request (§19.25.2): `unity-guid:<32 hex>`.
pub fn deps(bytes: &[u8], _limits: &Limits) -> Vec<String> {
    // WP-74A: never panics outward (a panic inside gives no dependencies).
    crate::limits::no_panic(|| {
        parse::parse(bytes)
            .map(|m| parse::texture_uris(&m))
            .unwrap_or_default()
    })
}
