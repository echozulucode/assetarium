//! Per-format metadata and rig signatures (Phase 4). Owner: analyzer-engineer (WP-41).
//! Contract: `docs/implementation-plan.md` §19.2 (contract v5). Only the lead edits this file.
//!
//! Pure functions over bytes: this crate opens no file. The caller (asset-catalog) reads the file
//! through `resolve`, and gives the analyzer a [`Fetch`] for files a model references, which only
//! returns files of the same pack release (§19.2.2). Every input is hostile until proven
//! otherwise: limits apply before parsing, and a failure is a recorded [`AnalysisEnvelope`] with
//! status `failed`, never a panic or an error that stops a batch.

pub mod atlas;
pub mod audio;
pub mod fbx;
pub mod font;
pub mod gltf_facts;
pub mod image_facts;
pub mod limits;
pub mod obj;
pub mod rig;
pub mod sheet;
// WP-72A (contract v5 §19.25.2)
pub mod dxf;
pub mod stl;
pub mod svg;
pub mod swf;
pub mod tds;
pub mod tiled;
pub mod unitymat;
// WP-76 (contract v5 §19.26.3)
pub mod blend;

pub use asset_core::facts::{AnalysisEnvelope, AnalysisStatus, IndexFacts};
pub use limits::Limits;

/// Loads a file referenced by the file being analyzed. `uri` is the reference exactly as written
/// in the file (untrusted). Implementations resolve it relative to the source file, refuse
/// anything outside the pack release, and enforce `Limits::max_fetch_bytes`.
pub type Fetch<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Analyzer versions. Bump one when its output changes; the cache misses on the new version.
pub mod versions {
    pub const GLTF: u32 = 1;
    pub const OBJ: u32 = 1;
    pub const MTL: u32 = 1;
    pub const FBX: u32 = 1;
    pub const IMAGE: u32 = 1;
    pub const ATLAS: u32 = 1;
    pub const AUDIO: u32 = 1;
    pub const FONT: u32 = 1;
    // Contract v5 §19.25.2 (WP-72).
    pub const SVG: u32 = 1;
    pub const SWF: u32 = 2; // WP-76 §19.26.5: ZWS facts, `shownFrames`
    pub const STL: u32 = 1;
    pub const TDS: u32 = 1;
    pub const DXF: u32 = 2; // WP-76 §19.26.7: binary DXF facts, `binaryCodeWidth`
    pub const TILED: u32 = 3; // WP-74A L1: stray <data> (2); WP-76 §19.26.6: projections (3)
    pub const UNITYMAT: u32 = 2; // WP-74C D3: rows record GUID targets
    pub const BLEND: u32 = 1; // Contract v5 §19.26.3 (WP-76)
}

/// Which analyzer handles a file, by lowercased extension (§19.2.1). `None`: no analysis.
pub fn analyzer_for(ext: &str) -> Option<(&'static str, u32)> {
    Some(match ext {
        "gltf" | "glb" => ("gltf", versions::GLTF),
        "obj" => ("obj", versions::OBJ),
        "mtl" => ("mtl", versions::MTL),
        "fbx" => ("fbx", versions::FBX),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tga" => ("image", versions::IMAGE),
        "xml" | "json" | "atlas" => ("atlas", versions::ATLAS),
        "wav" | "ogg" | "mp3" | "flac" => ("audio", versions::AUDIO),
        "ttf" | "otf" | "fnt" => ("font", versions::FONT),
        // Contract v5 §19.25.2 (WP-72).
        "svg" => ("svg", versions::SVG),
        "swf" => ("swf", versions::SWF),
        "stl" => ("stl", versions::STL),
        "3ds" => ("3ds", versions::TDS),
        "dxf" => ("dxf", versions::DXF),
        "tmx" | "tsx" => ("tiled", versions::TILED),
        "mat" => ("unitymat", versions::UNITYMAT),
        // Contract v5 §19.26.3 (WP-76).
        "blend" => ("blend", versions::BLEND),
        _ => return None,
    })
}

/// Run the analyzer for `ext` on `bytes`. Never panics outward: the body runs under
/// `catch_unwind`, and a panic becomes status `failed`, reason `panic`. `name` is the file stem
/// (for sheet hints such as `_16x16`), untrusted.
pub fn analyze(
    ext: &str,
    name: &str,
    bytes: &[u8],
    fetch: Fetch<'_>,
    limits: &Limits,
) -> Option<AnalysisEnvelope> {
    let ext = ext.to_ascii_lowercase();
    let (analyzer, version) = analyzer_for(&ext)?;
    if bytes.len() as u64 > limits.max_file_bytes {
        return Some(failed(analyzer, version, "limit:file_bytes"));
    }
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if limits::TEST_PANIC.with(|c| c.get()) {
            panic!("asset-analyze test hook");
        }
        match analyzer {
            "gltf" => gltf_facts::analyze_gltf(bytes, fetch, limits),
            "obj" => obj::analyze_obj(bytes, fetch, limits),
            "mtl" => obj::analyze_mtl(bytes, limits),
            "fbx" => fbx::analyze_fbx(bytes, limits),
            "image" => image_facts::analyze_image(bytes, &ext, name, &[], limits),
            "atlas" => atlas::analyze_atlas(bytes, &ext, limits),
            "audio" => audio::analyze_audio(bytes, &ext, limits),
            "font" => font::analyze_font(bytes, &ext, limits),
            "svg" => svg::analyze_svg(bytes, limits),
            "swf" => swf::analyze_swf(bytes, limits),
            "stl" => stl::analyze_stl(bytes, limits),
            "3ds" => tds::analyze_3ds(bytes, fetch, limits),
            "dxf" => dxf::analyze_dxf(bytes, limits),
            "tiled" => tiled::analyze_tiled(bytes, &ext, fetch, limits),
            "blend" => blend::analyze_blend(bytes, limits),
            _ => unitymat::analyze_unity_mat(bytes, fetch, limits),
        }
    }));
    Some(run.unwrap_or_else(|_| failed(analyzer, version, "panic")))
}

/// The URIs the renderer will request for a file (contract v5 §19.25.2), nested references
/// already joined (a TSX image becomes `dir(tsx)/image`; a MAT texture becomes
/// `unity-guid:<32 hex>`; an FBX gives its `facts.textures[].lookup` names, §19.26.2). Empty for
/// every format without dependencies (`ext` lowercased here).
pub fn deps(ext: &str, bytes: &[u8], limits: &Limits) -> Vec<String> {
    let ext = ext.to_ascii_lowercase();
    match ext.as_str() {
        "3ds" => tds::deps(bytes, limits),
        "tmx" | "tsx" => tiled::deps(bytes, &ext, limits),
        "mat" => unitymat::deps(bytes, limits),
        "fbx" => fbx::deps(bytes, limits),
        _ => Vec::new(),
    }
}

/// A failed envelope (helper for callers that could not even read the file).
pub fn failed(analyzer: &str, version: u32, reason: impl Into<String>) -> AnalysisEnvelope {
    AnalysisEnvelope {
        format: 1,
        analyzer: analyzer.to_owned(),
        version,
        status: AnalysisStatus::Failed,
        reason: Some(reason.into()),
        index: IndexFacts::default(),
        facts: serde_json::Value::Null,
    }
}
