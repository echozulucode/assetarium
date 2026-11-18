//! Limits for hostile files (§19.2.3). Checked before allocation; values are defaults that the
//! caller may lower for tests. Owner: WP-41.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Any single input file (model, image, audio, font, sidecar).
    pub max_file_bytes: u64,
    /// glTF JSON / GLB JSON chunk (as `refs`).
    pub max_json_bytes: u64,
    pub max_json_depth: usize,
    /// Referenced buffers and textures fetched for one model, in total.
    pub max_fetch_bytes: u64,
    /// Accessor elements read (positions + indices) per model.
    pub max_elements: u64,
    /// Decoded image pixels (w * h) and longest side.
    pub max_pixels: u64,
    pub max_side: u32,
    /// GIF / animated WebP frames inspected.
    pub max_frames: u32,
    /// FBX: node records visited and nesting depth.
    pub max_fbx_nodes: u64,
    pub max_fbx_depth: usize,
    /// OBJ / MTL / text sidecars: lines read.
    pub max_text_lines: u64,
    /// Audio: decoded seconds and packets.
    pub max_audio_seconds: u32,
    /// Font: glyphs inspected for coverage.
    pub max_glyphs: u32,
    /// Atlas / sheet: cells reported.
    pub max_cells: u32,
    /// Strings copied out of a file (names, clip names, joints) are cut at this many chars.
    pub max_name_chars: usize,
    /// At most this many names per list (clips, joints, materials, sub-textures).
    pub max_names: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_file_bytes: 256 * 1024 * 1024,
            max_json_bytes: 64 * 1024 * 1024,
            max_json_depth: 128,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_elements: 20_000_000,
            max_pixels: 64 * 1024 * 1024,
            max_side: 16_384,
            max_frames: 1_024,
            max_fbx_nodes: 2_000_000,
            max_fbx_depth: 64,
            max_text_lines: 4_000_000,
            max_audio_seconds: 1_200,
            max_glyphs: 65_536,
            max_cells: 65_536,
            max_name_chars: 128,
            max_names: 512,
        }
    }
}
