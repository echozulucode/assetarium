# WP-76 contract proposal (asset-architect, read-only)

Base: `/work/assetarium` main at `bfd696d`. I changed no file except this one.

## What I read and ran

**Read:**
- the brief, `docs/evidence/phase6/wp-76/brief.md`;
- `docs/implementation-plan.md` §19.24, §19.25 and §19.25.1–§19.25.9 in full;
- the template, `docs/evidence/phase6/wp-71-72/architect-proposal.md`;
- `docs/lessons.yaml` lesson 25 and `docs/issues.yaml` issues 31–34;
- QA-9 evidence: `n1.txt` (N1 timings and the O-2 repro), `n3-license.txt`, `scripts/gen_lic.py`;
- `docs/agent-team.md` (roster), `.claude/agents/` (role list), `justfile`.

**Code read:**
- asset-analyze:
  - `fbx.rs` (the node walk and the fact collector live in one file);
  - `swf.rs`, `parse/swfraw.rs`, `parse/tiled.rs` (struct fields), `parse/dxf.rs` (pair reader, `BINARY_SENTINEL`, `binary_acadver`);
  - `lib.rs` (`analyzer_for`, `versions`, `deps`), `limits.rs`, `Cargo.toml`.
- asset-render: `lib.rs`, `swf.rs` (frame-1 renderer, display list for frame 1 only), `tilemap.rs` (orthogonal only; a placeholder raster is returned and cached for other orientations), `drawing.rs` (binary DXF gives a placeholder raster), `mesh.rs`, `model.rs` (`ModelOptions`), `image2d.rs` (`fit`), `Cargo.toml`.
- asset-catalog:
  - `preview/source.rs` (`choose`, model order, `dep_key`, `render_key_with`);
  - `preview/mod.rs` (`key_version`, `snapshot_thumb_version`, `thumb_versions`, `dep_row_of`, OBJ aliases in `prepare_rec`, `render_source`, `failure_key`, `view_cache_key`, `cached_view`);
  - `preview/cache.rs` (failure memory keyed by key + `RENDERER_VERSION`);
  - `analysis.rs` (`analyze_finish`, `joined_key`, 8.3 resolution);
  - `license.rs` (CC0 guard and its tests), `config.rs` (`DEFAULT_HIDDEN_FORMATS`).
- asset-core:
  - `manifest.rs` `media_for_ext` (`blend` → `source`);
  - `formats.rs`;
  - `index/build.rs` (`pack_signature`, `full_signature_v5`, the analysis `Marker`, `count_cached_analysis`, envelope use in `load_pack_with`);
  - `index/sync.rs`, `index/schema.rs` (cache migrations).
- assetarium-app:
  - `commands.rs` (`VersionMemo`, `card_versions`, `warm_versions`, `get_cards`);
  - `protocol.rs` (`parse_thumb`, `serve_thumb`);
  - `thumbs.rs` (`ThumbSource`, `request`);
  - `dto.rs` (`PackFile`, `RasterViewDto`, `ViewerSource`, `AssetCard`).
- UI:
  - `src/viewers/model/parsers.ts` (`tdsTextureResolver`, `guardedManager`, the OBJ/MTL path, FBXLoader);
  - `src/viewers/raster/rasterMath.ts` (`pickViewSize`);
  - `src/api/types.ts`, `src/api/backend.ts`;
  - the hidden-format default in `src/stores/hiddenFormats.ts` and its tests.
- The swf 0.4.0 crate in `~/.cargo/registry`:
  - `read.rs` `decompress_swf` and `make_lzma_reader`;
  - lzma-rs 0.3.0 `decode/options.rs`, `decode/lzma.rs` and `decode/lzbuffer.rs`;
  - the features and dependencies of both crates.

**Commands:**
- `git log`, `git worktree list`, `df -h`, `du -sh target`;
- `sed`, `grep`, `ls` and `wc` reads;
- WebFetch and WebSearch (sources below).

| Check | Result | Source |
|---|---|---|
| ruzstd latest stable | 0.9.1 (2026-10-11), MIT, MSRV 1.87. Default features `hash` (twox-hash) and `std`. `StreamingDecoder::new`, `new_with_max_window_size`, `FrameDecoder::set_max_window_size`; the default max window is 100 MB | crates.io API; docs.rs `StreamingDecoder`, `FrameDecoder`, features page |
| lzma-rs | 0.3.0 (2023-01-04) is still the latest; MIT; no default features. `Options { unpacked_size, memlimit, allow_incomplete }`. `memlimit` bounds only the dictionary buffer, not the output. `UnpackedSize::UseProvided(Some(n))` stops decoding at n bytes and errors if the stream ends short | crates.io API; registry source |
| swf 0.4.0 LZMA path | `make_lzma_reader` calls lzma-rs with `UseProvided(None)` and `memlimit: None`, into a `Vec`, before the `.take(body_len)`. So the output is unbounded | registry source, `read.rs` lines 202–243 |
| `.blend` headers | Legacy: `BLENDER` + `_`/`-` (4- or 8-byte pointers) + `v`/`V` (little- or big-endian) + 3 digits = 12 bytes. New: `BLENDER` + `17` + `-` + `01` + `v` + 4 digits = 17 bytes. BHead4 = code, len i32, old u32, SDNAnr, nr = 20 B; SmallBHead8 = code, len i32, old u64, SDNAnr, nr = 24 B; LargeBHead8 (format 1) = code, SDNAnr i32, old u64, len i64, nr i64 = 32 B | blender-asset-tracer `blendfile/header.py` (autourdeminuit git); Blender 5.0 core release notes |
| FBX binary | Node record: EndOffset, NumProperties, PropertyListLen (u32 each; u64 from 7500), then NameLen u8. Null record 13 / 25 bytes. Array header ArrayLength, Encoding (0 raw, 1 zlib), CompressedLength (u32 in all versions) | code.blender.org "FBX binary file format specification", matching our `fbx.rs` |
| Binary DXF | 22-byte sentinel. Group codes are 2 bytes LE from R13 and 1 byte before. Before R13, extended codes are 255 + u16. Values: NUL-terminated strings, f64, i16, i32, i64, bool byte, binary chunk = u8 length + bytes | Autodesk "About Binary DXF Files" (2025) |
| Tiled | `renderorder` "only supported for orthogonal maps". `staggeraxis`/`staggerindex` for staggered and hexagonal; `hexsidelength` for hexagonal; `<tileoffset>`; layer `offsetx`/`offsety`. HexagonalRenderer `RenderParams`, `tileToScreenCoords`, row loops | doc.mapeditor.org TMX reference; mapeditor/tiled `src/libtiled/hexagonalrenderer.cpp` |

**Not run:**
- No build, test, `cargo tree` or `just`. Nothing was compiled.
- No asset file of Eric's was opened.
- Not verified:
  - lzma-rs decode throughput (it bounds the ZWS cap; gated in WP-76A2);
  - whether ruzstd's `StreamingDecoder` continues across concatenated frames (the contract requires it; WP-76A1 tests it);
  - Tiled's `mapBoundingRect` code. The contract defines the map rectangle as a union of cell boxes, which does not depend on it.

## Findings beyond the brief (they shape the contract)

1. **Three cached results would never be replaced, because their keys would not change:**
   - Non-orthogonal TMX maps render a placeholder raster that is stored under the TMX `rk:` key.
   - Binary DXF renders a placeholder raster under its `b3:` key.
   - ZWS SWF failures are remembered under the `b3:` key in `thumb_failures`.

   A new renderer alone fixes none of these, so §19.26.12 adds a key revision for DXF and TMX, and a failure-key revision for SWF.
2. **FBX rows have no `deps[]`; their textures are in `facts.textures[].lookup`.**
   - If FBX became a dependency format without a rule for this, `dep_row_of` would read an empty list. The key would then silently leave out textures.
   - Bumping the FBX analyzer instead would re-analyze every FBX and reload every Kenney and KayKit pack.
   - So the dependency URIs of an FBX are its `lookup` names, and FBX stays at version 1.
3. **A non-orthogonal TMX's intrinsic size must agree with its render.**
   - The index and `RasterViewDto` take width and height from TILED facts (w·tw × h·th). The raster viewer measures zoom against them, so an isometric render would be shown distorted.
   - So TILED goes to version 3, with an orientation-aware map rectangle shared by the analyzer and the renderer.
4. **lzma-rs `memlimit` is not an output cap.** The output is capped by `UseProvided(Some(declared − 8))` plus a capped writer. The swf crate's `lzma` feature is turned off, so no uncapped path remains linked.
5. **Issue 34 cannot be solved by scoping the closing sync alone.**
   - The analysis marker is computed from rows per blob. If `analyze pb` writes a row for a blob that pa shares, pa's marker moves, and pa reloads at the next sync wherever that sync runs.
   - Keeping pa's signature unchanged needs attribution: which pack's analysis job covered which row. Hence the claims table (§19.26.11).
6. **"Full stop plus newline" already ends a sentence.** `normalize_text` turns the newline into a space.
   - QA-9's `obs-period-newline` ("No credit required.\nCC0") suggests CC0, and that is the correct result.
   - v2 freezes this as a positive test; it is not a bug to fix.
7. **Disk.** `/work/assetarium/target` is 9.6 GB and 18 GB are free. Three parallel full-workspace target directories will not fit. Worktrees build only their own crates; `ci-core` runs one at a time (§2).

---

# 1. Contract text

### 19.26 WP-76: FBX and .blend previews, SWF frames, more TMX and DXF, QA-9 fixes (lead, 2026-11-20)

| § | Change |
|---|---|
| 19.25.6, 19.25.8 item 3 | Default hidden formats `["meta","txt","url","xml"]` when `config.toml` has no `[search] hidden_formats` key (§19.26.1) |
| 19.2.4, 19.3, 19.25.3 | FBX geometry in the CPU renderer. One node reader shared by facts and renderer. Model order glb > gltf > obj > 3ds > stl > fbx. `rk:` keys cover textures. FBX analyzer stays version 1 (§19.26.2) |
| 19.2.1, 19.25.3, 19.25.5 | Analyzer `blend` (v1) and a renderer for the embedded `TEST` thumbnail. Viewer kind `raster`. Media and grouping unchanged (§19.26.3) |
| 19.25.2 | Decompression caps for LZMA (ZWS), zstd and gzip (`.blend`) and FBX zlib arrays (§19.26.4) |
| 19.25.3, 19.25.5 | SWF frames through the display list. ≤ 120 sampled frames served by the `thumb` protocol with `f=` at 512 and 1024 px. `RasterViewDto.timeline`. SWF analyzer → 2 (§19.26.5) |
| 19.25.3 | TMX isometric, staggered and hexagonal maps; `renderorder`, `tileoffset`, layer offsets. TILED analyzer → 3 (§19.26.6) |
| 19.25.2, 19.25.3 | Binary DXF through the ASCII pipeline. DXF analyzer → 2 (§19.26.7) |
| 19.25.5, 19.25.8 item 1 | OBJ viewer `files[]` carries 8.3 aliases (`PackFile.alias`) (§19.26.8) |
| 19.25.9 item 1 | Card versions: a pending version is remembered per generation; lookups reuse connections (§19.26.9) |
| 19.25.9 item 4 | CC0 guard v2 (§19.26.10) |
| 19.2.6 | The analysis marker counts rows claimed by the pack's own analysis jobs. Signature string format unchanged; no index rebuild at upgrade (§19.26.11) |
| 19.3.2 | Key revisions: TMX and DXF keys change once; SWF failure memory is retried once. `RENDERER_VERSION` stays 1 (§19.26.12) |
| 2.2 | Pins `ruzstd =0.9.1` and `lzma-rs =0.3.0`; `swf` loses its `lzma` feature (§19.26.13) |

**Unchanged:**
- manifests, the ledger, grouping, `manifest::media_for_ext`, manifest `k`, IDs and handles;
- the §19.25.1 display table and `FORMATS_MARKER` (`+fmt2`);
- `RENDERER_VERSION` (1), `THUMB_SIZES`, `VIEW_SIZES`;
- MCP resources (64–512).

No change in this WP needs `pack update`, `pack regroup` or `--force`.

#### 19.26.1 Hidden formats default

- `asset_catalog::config::DEFAULT_HIDDEN_FORMATS = ["meta", "txt", "url", "xml"]`. It applies only when `[search] hidden_formats` is absent. A machine that has saved the key (through the dialog or by hand) keeps its list.
- TXT files stay in manifests and in the index. Licence detection and `LicenseInfo.file` are unaffected. A TXT-only asset is hidden from `search_assets`, the app search, `facet_counts` and cards, and is still counted in the `format` facet and `hiddenExcluded`.
- MCP instruction line 7, verbatim: `7. search_assets hides assets whose only formats are hidden on this machine (by default meta, txt, url and xml); naming a format in formats, or include_hidden_formats: true, shows them. list_taxonomy lists the formats and marks the hidden ones.`
- The `include_hidden_formats` parameter description says `(by default meta, txt, url and xml)`.
- UI: `DEFAULT_HIDDEN_FORMATS` in `src/stores/hiddenFormats.ts` and the mock default become the same list. The reset label reads `Reset to meta, txt, url and xml`.
- CLI `search` is unchanged (it applies no hidden formats).

#### 19.26.2 FBX geometry

**Node reader** (`crates/asset-analyze/src/parse/fbxnode.rs`, new; std + flate2; included by `asset-render` with `#[path]`, as `swfraw.rs` is):
- One reader for binary FBX (7000–7999; 13-byte records below 7500, 25-byte from 7500) and ASCII FBX 7.x. Both walks are iterative, with an explicit stack.
- A visitor receives `open(name, depth, props) -> Visit::{Skip, Enter}` and `close(name, depth)`.
- Properties:
  - scalars `Y C I F D L`, strings `S`, raw `R`;
  - arrays `f d l i b` as `ArrayRef { kind, len, data: Raw(&[u8]) | Zlib(&[u8]) | Ascii(&str) }`. An array is never decoded by the walk itself.
- Array decoding is separate: `read_f64s` / `read_i32s` / `read_i64s(arr, &mut ElementBudget) -> Result<Vec<_>, String>`.
  - Before allocating, `len` ≤ remaining budget, and for raw data `data.len() == len · elem`.
  - For zlib data: `len · elem ≤ clen · 1100 + 64`, and inflating must produce exactly `len · elem` bytes (it stops at one byte more → `malformed:array`).
  - ASCII: `*N { a: … }` with at most N numbers, N within the budget; a non-number → `malformed:array`.
- Node limits as today: `Limits::max_fbx_nodes` (2M) and `max_fbx_depth` (64).
- `fbx.rs` (facts) is rewritten as a visitor over this reader.
  - **Its output must not change.** The facts JSON is byte-identical on every existing FBX fixture, and `versions::FBX` stays 1.
  - The ASCII `a:` payload lines are still never tokenized for facts.
- `asset_analyze::deps("fbx", bytes, limits)` returns `facts.textures[].lookup` in fact order (non-empty, first occurrence only). The renderer calls `fetch` only with these strings.

**Renderer** (`asset_render::fbx::render_fbx(bytes, fetch, &ModelOptions) -> Result<Raster, RenderError>`, new module `fbx.rs`):
- The §19.3.1 camera, shading, supersampling and coverage retry. Double-sided, as the viewer draws FBX. Opaque. Transparent background.
- **Accepted inputs:**
  - binary 7000–7999;
  - ASCII with `FBXVersion` ≥ 7000. ASCII 6.x → `Unsupported` (placeholder).
- **Drawn:** `Objects/Model` nodes of subtype `Mesh` that have at least one `Geometry` of subtype `Mesh` connected (`C: "OO", geometry, model`). A geometry shared by several models is drawn once per model.
- **Geometry:**
  - `Vertices` (`d` or `f`) and `PolygonVertexIndex` (`i`). A negative index `k` ends a polygon and stands for vertex `−k − 1`.
  - Polygons are fan-triangulated. A polygon with fewer than 3 vertices, or with an index out of range, is dropped and counted.
- **Layer elements** (only the element with layer index 0 of each type):
  - `LayerElementNormal` (`Normals`, `NormalsIndex`), `LayerElementUV` (`UV`, `UVIndex`), `LayerElementMaterial` (`Materials`).
  - `MappingInformationType`: `ByPolygonVertex`, `ByVertice`/`ByVertex`, `ByPolygon`, `AllSame`.
  - `ReferenceInformationType`: `Direct`, `IndexToDirect` / `Index`.
  - Without normals, flat normals are used. UV `v` is flipped (`1 − v`) into the renderer's top-left texture space.
- **Transforms:**
  - Each model's global matrix = parent global × T × Roff × Rp × Rpre × R × Rpost⁻¹ × Rp⁻¹ × Soff × Sp × S × Sp⁻¹, then × geometric T × R × S for the geometry.
  - Inputs are read from `Properties70`: `Lcl Translation`, `Lcl Rotation`, `Lcl Scaling`, `PreRotation`, `PostRotation`, `RotationOrder` (0–5 = XYZ, XZY, YZX, YXZ, ZXY, ZYX, applied to `Lcl Rotation` only; pre- and post-rotation are XYZ), `RotationPivot`, `ScalingPivot`, `RotationOffset`, `ScalingOffset`, `GeometricTranslation`, `GeometricRotation`, `GeometricScaling`. Missing values are identity. Angles are in degrees.
  - Parents come from `C: "OO", model, model`; parent 0 is the root.
  - The chain is at most 256 deep. A cycle cuts the chain at the repeated node, which is treated as a root, and is counted.
- **Axes:** `GlobalSettings` `UpAxis` / `UpAxisSign` turn the scene so that up is +Y:
  - UpAxis 1: unchanged;
  - UpAxis 2: (x, z, −y);
  - UpAxis 0: (−y, x, z);
  - sign −1: an extra 180° about Z.

  `UnitScaleFactor` does not affect the image (the camera fits).
- **Skinning:** skinned meshes are drawn in bind pose. Deformers, clusters and poses are ignored, and the geometry is drawn with its model's global matrix.
- **Materials:**
  - The materials connected to a model (`OO material → model`) in connection order are the targets of `LayerElementMaterial` indices.
  - Colour = `DiffuseColor` (or `Diffuse`) × `DiffuseFactor` (default 1). Without a material: grey 0.8.
  - Texture: the texture connected to the material by `OP … "DiffuseColor"` (else the first texture connected by `OO`).
  - Its file is the `Video` connected to it, else the texture's own `RelativeFilename`/`FileName`, under the same `lookup` rule as the facts.
  - A `Video` `Content` (`R`) that is non-empty and ≤ 16 MiB is decoded before any fetch (embedded texture).
  - Otherwise `fetch(lookup)` is called: at most 256 calls, decoded textures ≤ `max_texture_pixels`.
  - A texture that fails leaves the colour only.
- **Limits** (checked before allocating):
  - file ≤ `max_fetch_bytes`;
  - the element budget is `max_elements` (20M) over all decoded arrays;
  - ≤ 100,000 models and ≤ 100,000 geometries;
  - ≤ 4,000,000 triangles drawn, else `Limit`;
  - the §19.25.4 bar (2 s, no escaped panic, peak RSS < 512 MB).

**Selection and keys** (`preview::source`):
- `MODEL_ORDER = ["glb", "gltf", "obj", "3ds", "stl", "fbx"]` in `choose_display`.
- In the `model` media branch: glb > gltf > obj, then an FBX representation. Format ID `fbx` is taken before `fbx-unity`. The source is `PreviewSource::Model { format: "fbx", path }` for both IDs.
- FBX is a dependency format:
  - `dep_ext` gives `fbx`;
  - `DEP_FORMATS` gains `fbx`;
  - the key is `rk:` + `dep_key("fbx", blob, pairs)`, where `pairs` are `(lookup, blob)` of the resolved lookups.
- Lookups come from the current `fbx` analysis row's `facts.textures[].lookup` (`dep_row_of` reads this field for analyzer `fbx`), else from `asset_analyze::deps` on the bytes.
- **Resolution** through the catalog fetcher (§19.25.4):
  1. the lookup joined to the FBX's folder;
  2. if that fails and the lookup has folders, its final component in the FBX's folder;
  3. the §19.25.8 item 1 8.3 rule (same folder).
- A glb, gltf, obj, 3ds or stl representation always wins over the FBX.
- The 3D viewer is unchanged (FBXLoader). FBX texture resolution in the viewer is out of scope.

#### 19.26.3 `.blend`

**Parser** (`crates/asset-analyze/src/parse/blend.rs`, new; std + flate2 + ruzstd; shared with asset-render by `#[path]`):
- **Container:**
  - `1F 8B` → gzip (flate2 `GzDecoder`, one member);
  - `28 B5 2F FD` → zstd (ruzstd). Frames are decoded in sequence and skippable frames (`0x184D2A50`–`5F`, ≤ 1 MiB each) are skipped. The max window is 64 MiB per frame (`set_max_window_size`);
  - otherwise uncompressed.

  Decoding is a stream: nothing holds the decompressed file.
- **Header:**
  - Legacy: 12 bytes `BLENDER` + `_`/`-` + `v`/`V` + 3 digits.
  - New: 17 bytes `BLENDER17-01v` + 4 digits. Format version 1: pointer size 8, little-endian.
  - Anything else → `failed`, `malformed:header`.
- **BHead:** 20 B (4-byte pointers), 24 B (8-byte, legacy) or 32 B (format 1, fields `code, SDNAnr, old, len i64, nr i64`), in the file's byte order.
  - Each block's data is skipped by `len`. `len` < 0, or beyond the stream → stop, `partial`, `malformed:block`. `ENDB` ends the walk.
- **TEST block:** data = i32 width, i32 height, then width·height RGBA rows, bottom-up.
  - Accepted only when 1 ≤ w, h ≤ 1024 and `len == 8 + 4·w·h`. Otherwise it is ignored with warning `thumbnail_malformed`.
- **Limits:**
  - the analyzer reads at most 256 MiB of the (decompressed) stream and ≤ 1,000,000 blocks; past either, `blockCountsTruncated: true`, status `ok`;
  - the renderer stops after the TEST block, or after 64 MiB without one;
  - a refused window or a decoder error → `partial`, `malformed:compression` with header facts only.

**Analyzer** `blend` (`versions::BLEND = 1`, `analyzer_for("blend")`):
```text
BlendFacts { fileVersion: u32 (300, 500), version: string ("3.0", "5.0"), headerFormat: 0|1,
             pointerSize: 4|8, endian: "little"|"big", compression: "none"|"gzip"|"zstd",
             thumbnail?: { width: u32, height: u32 }, blocks: u64,
             blockCounts: { <code>: u64 } (≤ 64 codes; codes of 4 printable ASCII chars, trailing NULs cut, else "?"),
             blockCountsTruncated: bool, warnings: string[] }
```
- Index facts: none. The asset's index media stays `source`.
- `ANALYZED_EXTS` and the `count_cached_analysis` extension list gain `blend`. No signature moves until a blend row exists.

**Renderer:** `asset_render::blend::render_blend(bytes, max_side) -> Result<Raster, RenderError>`.
- The TEST image flipped to top-down, then `image2d::fit(&r, max_side)` (upscale ≤ 8×).
- No TEST → `Ok(placeholder("source", "BLEND", max_side))`.

**Selection:**
- In `choose`, an asset of media `source` with a representation whose extension is `blend` → `PreviewSource::Format { ext: "blend", path }`.
- Key `b3:<blob>`, the same value from the snapshot.
- `RASTER_FORMATS` gains `blend`.

**Viewer:**
- kind `raster`, `view.sizes = [1024]`, width and height from `facts.thumbnail`;
- when a current row says there is no thumbnail → kind `none`, problem `no embedded thumbnail`.

**Grouping:** unchanged. The ledger media for `.blend` stays `source` (`media_for_ext`), so a `.blend` is never merged into a model asset. `.blend` stays visible (not hidden).

#### 19.26.4 Decompression caps

| Input | Decoder | Cap (checked before or while decoding) | Over the cap |
|---|---|---|---|
| SWF `CWS` | flate2 (via `swf::decompress_swf`) | declared length ≤ 128 MiB (unchanged); `.take(declared − 8)` | `limit:uncompressed` |
| SWF `ZWS` | lzma-rs 0.3.0, called by `swfraw::open`. Input `bytes[12..]` (5 property bytes, then the stream; the compressed-length field is ignored, as Flash does). `UnpackedSize::UseProvided(Some(declared − 8))`, `memlimit: Some(declared − 8)`, into a writer that errors past `declared − 8` | `declared ≤ ZWS_MAX_UNCOMPRESSED` (128 MiB, lowered by the WP-76A2 gate if needed, never below 32 MiB) | `limit:uncompressed`; a short or bad stream → `malformed:lzma` (analyzer `partial` with header facts) |
| `.blend` zstd | ruzstd 0.9.1 `StreamingDecoder`, max window 64 MiB | 256 MiB of output for facts, 64 MiB for the thumbnail | facts truncated / no thumbnail |
| `.blend` gzip | flate2 `GzDecoder` | the same | the same |
| FBX arrays | flate2 `ZlibDecoder` | exactly `len · elem` bytes; ratio ≤ 1100:1; element budget 20M | `limit:elements` / `malformed:array` |
| TMX layers | unchanged (zlib/gzip ≤ 64 MiB and exactly 4·w·h; zstd → `unsupported:zstd`) | | |

- A ZWS file is decoded into an `FWS` buffer and handed to `swf::decompress_swf`. Peak memory is about 2 × the declared size.
- The `swf` crate is built without `lzma`, so its uncapped LZMA path is not compiled.

#### 19.26.5 SWF frames

**Frames and sampling** (in `parse/swfraw.rs`, shared):
- `N` = the number of top-level `ShowFrame` tags before `End`, at most 65,535; a file with none has N = 1.
- `frame_rate` = the header's fixed-8.8 value. If it is not finite or ≤ 0 → 12; it is clamped to [1, 60].
- `sample_frames(N)`:
  - N ≤ 120 → `1..=N`;
  - otherwise `s_i = 1 + ⌊i·(N − 1) / 119⌋` for i = 0…119 (strictly increasing, first 1, last N).
- `asset_render::swf::timeline(bytes) -> Result<Timeline, RenderError>`, with `Timeline { frames: u32, frame_rate: f32, sample: Vec<u32> }`.

**Display list** (`asset_render::swf::render_swf_frame(bytes, frame, max_side)`, frame 1-based, 1 ≤ frame ≤ N):
- **Timeline walk:** top-level tags are processed in order up to the `frame`-th `ShowFrame`. Definitions met on the way are kept: DefineShape 1–4, DefineMorphShape 1–2, DefineSprite, DefineBits/JPEG2/3, Lossless 1–2, JPEGTables.
- **Placement tags:**
  - PlaceObject (v1) places a character with a matrix and an optional colour transform.
  - PlaceObject 2/3:
    - `Place(id)` on an empty depth creates an instance whose `placed_at` is the current frame of its timeline;
    - `Replace(id)` changes the character and keeps matrix, colour transform and ratio unless given; a sprite restarts (`placed_at` = now);
    - `Modify` updates the given fields; a sprite keeps its timeline.
  - RemoveObject 1/2 removes the depth.
- **Sprites:** a sprite placed at parent-local frame p, with n_s ≥ 1 frames, is at local frame `((q − p) mod n_s) + 1` when its parent is at local frame q. Sprites loop, as Flash does without ActionScript. Nesting ≤ 8.
- **Morph shapes:**
  - `ratio / 65535` interpolates start and end: edge records paired in order, anchors and controls, solid colours, gradient stops and matrices, line widths and colours.
  - A straight edge paired with a curve is a curve with its control point at the midpoint.
  - Records that do not pair (different counts) → the start shape is drawn.
- **Drawing:** in depth order. Colour transforms compose parent-after-child as today. Clip layers, text, buttons and ActionScript are not drawn (as WP-72).
- **Limits:**
  - WP-72 limits per frame request;
  - tags replayed ≤ 200,000, sprite steps ≤ 2,000,000;
  - the WP-74A paint budget per frame;
  - the §19.25.4 bar per frame.
- `render_swf(bytes, max_side)` (the thumbnail) is `render_swf_frame(bytes, 1, max_side)`. **Its pixels must equal the WP-72 renderer's** on every WP-72 and WP-74 SWF fixture (goldens recorded before the refactor).

**Analyzer** `swf` → version 2:
- ZWS gets full facts (status `ok` when complete).
- Facts gain `shownFrames: u32` (= N).
- Everything else is unchanged.

**Protocol** (`thumb`):
- `GET http://thumb.localhost/{asset_id}/{size}?f={frame}&v={version}`.
- With `f`:
  - `size` must be exactly 512 or 1024 (no snapping, else 400);
  - the asset's viewer must be `raster` with source `swf` and N ≥ 2;
  - `frame` must be in its `sample`;
  - otherwise 404.
- Answer: PNG. Cache-Control as for view sizes (immutable only when `v` equals the token and the frame rendered).
- Frames are rendered on demand on the thumbnail pool and never by `thumbs` jobs.
- `asset_render::FRAME_SIZES: [u32; 2] = [512, 1024]` (lead, `lib.rs`).
- Cache:
  - file `{h}-r{rv}-s{size}-f{frame}.png`;
  - `thumbs` row key `<render key>#f<frame>`;
  - failure key `<render key>#swf2#f<frame>@<size>`.
- API:
  - `PreviewService::cached_frame(reader, asset, size, frame) -> Result<Option<Thumb>, CatalogError>` (cache only, never reads asset files);
  - `PreviewService::frame(reader, asset, size, frame) -> Result<Thumb, CatalogError>`;
  - `ThumbSource` gains both, with defaults returning `NotFound`;
  - the pool's in-flight key becomes `(asset, size, frame)`, with frame 0 meaning none;
  - the dev bridge passes `f` through.

**DTO** (app `dto.rs`, `types.ts`):
```text
RasterViewDto { sizes: u32[], version: string, width?: u32, height?: u32, timeline?: TimelineDto }
TimelineDto   { frames: u32, frameRate: f32, sample: u32[] (≤ 120), sizes: u32[] (= [512, 1024]) }
```
- `timeline` is present only for SWF with N ≥ 2. It comes from the current `swf` v2 row (`shownFrames`, `frameRate`), else from `asset_render::swf::timeline` on the file (`format_view` may read the file).
- `version` is the existing render-key version. Frame URLs use it.
- `backend.ts` gains `frameUrl(card: {id, thumbVersion}, size, frame): string`.

**Viewer (scrubber):**
- A slider over `sample` indices, play/pause, ←/→ to step, space to play or pause, label `frame k / N`.
- Frame size: 1024 when DPR ≥ 2 or the viewport is wider than 600 CSS px, else 512.
- Sample i is shown for `(sample[i+1] − sample[i]) / frameRate` s, and the last one for `1 / frameRate`. Playback loops.
- Prefetch ≤ 4 frames ahead with ≤ 2 requests in flight, stopped on pause or asset switch. A failed frame keeps the previous image and marks its tick.
- Only `thumb` URLs are loaded; SWF bytes never reach the web view.

#### 19.26.6 TMX projections

**Shared** (`parse/tiled.rs`):
- `Map` gains `stagger_axis` (`x`|`y`, default `y`), `stagger_index` (`odd`|`even`, default `odd`), `hex_side_length` (≥ 0, default 0, clamped to the tile size), `render_order` (`right-down` default, `right-up`, `left-down`, `left-up`).
- `Layer` gains its effective `offset` (own `offsetx`/`offsety` plus enclosing groups').
- `Tileset` gains `tile_offset` (`<tileoffset x y>`, px, +y down).
- `cell_box(map, x, y) -> (x0, y0, w, h)` and `map_rect(map) -> (x0, y0, w, h)` are new. `map_rect` is the union of the cell boxes of every cell (finite: all w×h; infinite: every cell of every chunk of every tile layer).

**Cell boxes** (tw, th = map tile size; integer arithmetic as Tiled):

| Orientation | Top-left of cell (x, y); box size |
|---|---|
| orthogonal | (x·tw, y·th); tw × th |
| isometric | ((x − y)·tw/2 + ox − tw/2, (x + y)·th/2) with ox = H·tw/2, where H = map height in cells; tw × th |
| staggered | hexagonal with side length 0 (the attribute is ignored) |
| hexagonal | `sideX = axis x ? hex : 0`, `sideY = axis y ? hex : 0`, `offX = (tw − sideX)/2`, `offY = (th − sideY)/2`, `colW = offX + sideX`, `rowH = offY + sideY`, `TW = colW + offX`, `TH = rowH + offY`, `stagger(i) = (i & 1) ^ (index == even)`. Axis x: (x·colW, y·(TH + sideY) + (stagger(x) ? rowH : 0)). Axis y: (x·(TW + sideX) + (stagger(y) ? colW : 0), y·rowH). Box TW × TH |
| oblique, anything else | placeholder `TMX` (as today) |

**Drawing:**
- A tile image (dw × dh after a diagonal flip) is anchored at the bottom-left of its cell box, then shifted by the tileset `tile_offset` and the layer offset. Flips and opacity as today.
- The output fits `map_rect` (longest side `max_side`, nearest sampling). Parts outside it are clipped, as orthogonal tall tiles already are.
- **Order** within a layer:
  - orthogonal by `render_order` (right-down: y ↑ then x ↑; right-up: y ↓, x ↑; left-down: y ↑, x ↓; left-up: y ↓, x ↓) over global cell coordinates, including infinite chunks;
  - isometric by (x + y) ↑ then x ↑;
  - staggered and hexagonal by box top ↑ then box left ↑.
  - `renderorder` applies to orthogonal maps only, as in Tiled.
- **Not supported** (recorded, drawn as if absent): `tilerendersize="grid"`, `fillmode`, image-collection tilesets, parallax.
- **Hexagonal is drawn, not a placeholder.** It is the staggered code with a side length, so it costs only the `hex` terms.

**Analyzer** `tiled` → version 3:
- TMX facts gain `staggerAxis`, `staggerIndex`, `hexSideLength`, `renderOrder`.
- Index width and height = `map_rect` size, which is unchanged for orthogonal maps.
- `RasterViewDto.width/height` = the same.

#### 19.26.7 Binary DXF

- `parse/dxf.rs` gains `binary_pairs(bytes) -> Result<BinaryPairs, String>`:
  ```text
  BinaryPairs { text: String, spans: Vec<(i32, u32, u32)> }   // fn pairs(&self) -> Vec<Pair<'_>>
  ```
  Every value is rendered as text into one arena, so `structure()` and `geometry()` run unchanged.
- **Code width:** after the 22-byte sentinel, `00 00` → 2-byte LE codes (R13+); `00` followed by a non-zero byte → 1-byte codes (before R13), where `255` is followed by a u16 code. Anything else → `malformed:binary_dxf`.
- **Values by code** (the ASCII DXF type ranges):

  | Type | Codes |
  |---|---|
  | string (NUL-terminated, ≤ 65,535 bytes, lossy UTF-8) | 0–9, 100–102, 105, 300–309, 320–369, 390–399, 410–419, 430–439, 470–481, 999, 1000–1003, 1005–1009 |
  | f64 (written with Rust `{}`, which round-trips) | 10–59, 110–149, 210–239, 460–469, 1010–1059 |
  | i16 | 60–79, 170–179, 270–289, 370–389, 400–409, 1060–1070 |
  | i32 | 90–99, 420–429, 440–459, 1071 |
  | i64 | 160–169 |
  | bool byte (`0`/`1`) | 290–299 |
  | binary chunk (u8 length + bytes, written as hex) | 310–319, 1004 |
  | any other code | stop, `malformed:group_code` |

- **Limits:** ≤ 2,000,000 pairs (`limit:lines`), arena ≤ 64 MiB (`limit:bytes`), then the existing ASCII limits.
- Text entities stay skipped.
- **Analyzer** `dxf` → version 2: binary files get full facts with status `ok`, plus `binaryCodeWidth: 1|2`.
- **Renderer:** `render_dxf` draws binary files like ASCII ones (the placeholder is removed).

#### 19.26.8 OBJ viewer aliases

- `PackFile` (app `dto.rs`, `types.ts`) gains `alias?: string` (`skip_serializing_if = None`).
- For an OBJ viewer, `files[]` is the companions, plus one entry per `Prepared.aliases` pair:
  - `rel`, `packPath` and `size` are those of the resolved file;
  - `alias` is the reference's joined key (the `RelPath::key()` form that `joined_key` gives, `/`-separated, as the catalog lowercases it).
- New: `asset_catalog::preview::obj_aliases(reader, asset) -> Result<Vec<(String, FileEntry)>, CatalogError>` (the same list the thumbnail uses).
- **Viewer:** the OBJ `LoadingManager` URL modifier, given a URL under `packBase()`:
  1. strips the base and the `{pack}/` segment;
  2. percent-decodes each segment, joins them with `/` and lowercases the result;
  3. if that equals an entry's `alias` (lowercased), returns `packUrl(entry)`.

  Otherwise the existing guard applies (pack base, `blob:`, `data:` only). Alias entries never widen what may be fetched: they map only to `packUrl` of listed files.

#### 19.26.9 Card versions (issue 32)

- `asset_catalog::preview::CardVersion = Known(String /* 12 hex */) | Pending | Unknown`.
  - `Pending`: a dependency source (3DS, TMX, TSX, MAT, FBX) without a current analysis row, or `unity-guid:` references not resolved in this process.
  - `Unknown`: an error or an unknown ID.
- `asset_catalog::preview::VersionLookup` is opaque and `Send`.
  - `VersionLookup::new()` opens nothing.
  - `versions(&mut self, reader, ids) -> Vec<CardVersion>` keeps one index read connection and one cache connection open across calls, with prepared statements cached. They are reopened when (index path, epoch) changes, or after an error.
  - The current `thumb_versions` becomes a wrapper over a temporary lookup (the CLI and MCP are unchanged).
- **App `Session`:**
  - holds two lookups: `fg` for `get_cards` and `bg` for the background pass, each behind its own mutex, so a card call never waits for a background batch;
  - `fg` is opened when the session opens.
  - `VersionMemo` slots become `Unset | Known([u8; 12]) | Pending`. `Known` and `Pending` are remembered for the snapshot (epoch, generation); `Unknown` is asked again.
  - A pending card's `thumbVersion` is the token of the last served thumbnail, else empty.
- §19.25.9 item 1 is amended: a dependency card's version stays empty until the first generation after its analysis row exists, or until its first thumbnail is served.
- `ThumbSource::versions` returns `Vec<CardVersion>`.
- **Gate:** 200-row `get_cards`, p95 < 10 ms (release build, as QA-9 measured) in every state of the WP-76C2 acceptance list.

#### 19.26.10 CC0 guard v2 (issue 33)

**Evidence.** The strong form `publicdomain/zero/1.0` is never negated. The phrase `creative commons zero`, and a bare `cc0` (as a word), count as evidence unless any of these holds:
1. **Negated.**
   - Within its sentence, one of the 6 words before it is one of: `not`, `no`, `non`, `never`, `isn't`, `doesn't`, `don't`, `aren't`, `wasn't`, `weren't`. Straight or curly apostrophe; `does not` and `is not` are covered by `not`.
   - A sentence ends at `.`, `!`, `?` or `;` followed by whitespace or the end of the text. A line break is whitespace, so `No credit required.\nCC0` is **not** negated.
2. **Inside a foreign URL.** The token (up to whitespace or `" ' ( ) [ ] < >`) contains a URL around the match, and that URL does not contain `creativecommons.org/publicdomain/zero/`. A URL is one of:
   - `scheme://…`;
   - `www.…`;
   - scheme-less `host.tld/…`, where host = labels `[a-z0-9-]+` joined by `.`, the TLD is `[a-z]{2,24}`, and the host is directly followed by `/`.
3. **RTF or HTML.** The file is RTF or HTML (markup rule unchanged).

**Unchanged:** every other SPDX rule and the ambiguity rules.

**Tests:**
- **Must suggest `CC0-1.0`:**
  - every existing positive unit test;
  - QA-9 `n3` positives (`pos-kenney`, `pos-legalcode`, `pos-html-pdzero`, `pos-html-pdzero-text`, `pos-readme`, `pos-no-attrib-then-cc0`, `rtf-pdzero`);
  - `obs-period-newline`;
  - `Not included in this bundle are the CC0 sound effects` (7 words).
- **Must suggest nothing:**
  - QA-9 `obs-4words`, `obs-doesnt`, `obs-never`, `obs-not-ccz`, `obs-bare-domain`;
  - every existing negative.
- **Accepted false negative, documented by a test:** `Free to use, no attribution required, CC0 1.0` (one sentence, `no` 4 words before) → no suggestion. The GUI then pre-fills nothing, which is the safer error.

#### 19.26.11 Analysis claims (issue 34)

**Cache tables** (`cache.sqlite3`; created `IF NOT EXISTS` whenever the cache is opened, like the FK indexes of §19.25.9 item 2; `user_version` stays 2, so an older build still opens the file):
```sql
CREATE TABLE IF NOT EXISTS analysis_claims (slug TEXT NOT NULL, blob TEXT NOT NULL, analyzer TEXT NOT NULL,
  version INTEGER NOT NULL, created_at INTEGER NOT NULL, PRIMARY KEY (slug, blob, analyzer)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS cache_flags (name TEXT PRIMARY KEY, value TEXT NOT NULL);
```

**Marker of pack P** (the `+a<n>.<v>` part of `full_signature_v5`; same accumulator, same string format):
- **Claimed mode** (`cache_flags.claims = 'v1'`): add `(c.version, c.created_at)` for each claim c with `c.slug = P`, `c.analyzer ≠ 'refs'`, `c.blob ∈ B(P)` (the distinct `b3:` hashes of P's current files with an `ANALYZED_EXTS` extension), and an existing `analysis` row `(c.blob, c.analyzer)`.
- **Backfill mode** (flag absent): the marker as before, over every row of B(P). The sync or rebuild that computes it also upserts one claim per such row with the row's `(version, created_at)`.
  - When one sync or rebuild has done this for every pack of the catalog and committed, it sets `claims = 'v1'`.
  - Both modes give the same value for every pack at the switch.
- `count_cached_analysis` (index side) and `load_pack_with` (build side) use the same rule.

**Writers:**
- `analyze_finish` (also on cancel) upserts, in one transaction before its `sync_index`, a claim for each item finished in the job (written or found current), times each pack in the job's selection whose current manifest has the blob. The claim carries the row's `(version, created_at)`.
- Nothing else writes claims. Claims of a pack that the sync removes are deleted.

**Facts** in index rows still come from every current row of the pack's blobs. Claims decide only when a pack reloads.

**Consequences:**
- `analyze pb` moves only the signatures of packs in its selection.
- A pack shares the facts of a blob that another pack analyzed once it is analyzed itself (rows found current are claimed, so it reloads), or once it reloads for any other reason.
- `analyze --force` on pb does not move pa.

**Existing indexes:**
- No rebuild. Stored `catalog_sig` values stay byte-identical across the upgrade.
- The first sync fills the claims table, about 1 s per 250k analyzed blobs, once.
- An older build ignores the tables. Rows it writes reach this build's index at the next reload or analyze.

**Proof:** QA-9 O-2. Pack pa = 3,000 PNGs never analyzed; pack pb = 2 PNGs, one a byte copy of a pa file. After `analyze pb`:
- `packs.catalog_sig` of pa is byte-identical;
- pb's has changed;
- the sync reports `packs_updated == ["pb"]`.

#### 19.26.12 Keys, caches and identity per format

- New helper `preview::source::rev_key(tag, inner) = "rk:" + hex(BLAKE3(tag + "\n" + inner))`.
- Format revisions: `dxf` 2 and `tmx` 2 wrap their keys. `swf` 2 applies to the failure key only (`<key>#swf2`, before any `#f…` or `@size`).

| Format | Thumbnail key before → after | Existing cache | Card `thumbVersion` | Analyzer | Index, manifest, grouping, IDs |
|---|---|---|---|---|---|
| FBX-only model (no glb/gltf/obj/3ds/stl rep) | `ph:model:FBX` → `rk:` dep key (§19.26.2) | placeholders are no longer looked up; rendered on demand or by `thumbs` | needs the FBX v1 row (existing rows are valid) | fbx 1 (unchanged) | none |
| Model with glb/gltf/obj/3ds/stl and FBX | unchanged | kept | unchanged | — | none |
| `.blend` | `ph:source:BLEND` → `b3:<blob>` | re-rendered on demand | known from the snapshot | blend 1 (new) | none; media `source` |
| SWF | unchanged (`b3:`); failure key `#swf2` | thumbnails and views kept (frame-1 pixel gate); remembered failures (ZWS) retried once; frames are new files | unchanged | swf 2 (re-analysis) | none |
| TMX | `rev_key("tmx@2", dep key)` | every TMX re-renders once | pending until TILED v3 rows exist | tiled 3 (re-analysis) | index width/height of non-orthogonal maps change after re-analysis; nothing else |
| TSX | unchanged | kept | pending until TILED v3 rows exist (row version) | tiled 3 | none |
| DXF | `rev_key("dxf@2", b3)` (views keep `-w2`) | every DXF re-renders once | known (snapshot) | dxf 2 (re-analysis) | none |
| OBJ | unchanged | kept | unchanged | — | none (viewer `files[]` only) |
| TXT | — | — | — | — | search default only |

- No row of this table changes identity, the manifest or grouping, so none needs Eric.
- Analyzer bumps take effect when the user runs `analyze`. Under §19.26.11 only the analyzed packs reload.

#### 19.26.13 New dependencies (exact pins; pure Rust)

| Crate | Pin | Features | Used in | Licence |
|---|---|---|---|---|
| `ruzstd` | `=0.9.1` | `default-features = false`, `std` (no `hash`: checksums are not verified; outputs are capped) | asset-analyze, asset-render (`parse/blend.rs`) | MIT (MSRV 1.87 ≤ 1.97) |
| `lzma-rs` | `=0.3.0` (already in the lock through swf) | none | asset-analyze, asset-render (`parse/swfraw.rs`) | MIT |
| `swf` | `=0.4.0` | `default-features = false`, `flate2` (**`lzma` removed**) | as before | MIT OR Apache-2.0 |

- `flate2 =1.1.11` is unchanged (gzip `.blend`, FBX arrays).
- No UI dependency.
- The lead verifies:
  - `cargo tree -i lzma-rs`: only asset-analyze and asset-render depend on it;
  - `cargo tree -e features -i swf`: no `lzma` feature;
  - `cargo tree -i ruzstd`: no `twox-hash`.

---

# 2. Work packages

**Worktree rule (lesson 25, 18 GB free):**
- Each Rust worktree uses `CARGO_TARGET_DIR=/work/targets/wp76-<wp>` with `CARGO_INCREMENTAL=0`. The target is deleted at merge.
- At most **3 Rust worktrees at a time**. While developing, each builds only its crates (`cargo test -p …`, `cargo clippy -p …`).
- A full `just ci-core` runs at hand-off, **one worktree at a time**, scheduled by the lead.
- Before a third Rust worktree starts, `df -h /work` must show ≥ 8 GB free. Otherwise it waits.
- The UI worktree needs no Rust target.

**WP-76F (lead freeze commit)** contains:
- §19.26;
- DTO fields:
  - app `dto.rs`: `RasterViewDto.timeline`, `TimelineDto`, `PackFile.alias`;
  - `src/api/types.ts`;
  - `src/api/backend.ts` `frameUrl`;
  - regenerated `src/api/fixtures/*.json`;
- registry and stubs:
  - `asset-analyze/src/lib.rs`: `pub mod blend`, `analyzer_for("blend")`, dispatch, `deps("fbx")`, `versions::{BLEND = 1, SWF = 2, DXF = 2, TILED = 3}`;
  - `asset-render/src/lib.rs`: `pub mod blend; pub mod fbx;`, `FRAME_SIZES`;
  - `todo!()` stubs for every new public function;
  - `examples/gen_pathological.rs`: `mod` lines and calls for `pathological/wp76_fbx_blend.rs` and `pathological/wp76_swf_tmx_dxf.rs` (stubs returning nothing);
- every `Cargo.toml` and `Cargo.lock` (§19.26.13).

Gate: `just ci-core` and `just ci-ui` green on the stubs.

| WP | Role | Owned paths (\* new) | Acceptance | Stop |
|---|---|---|---|---|
| **76A1** FBX + blend | analyzer-engineer | `asset-analyze/src/{fbx.rs, parse/fbxnode.rs*, blend.rs*, parse/blend.rs*}`, `asset-render/src/{fbx.rs*, blend.rs*}`, `asset-analyze/examples/pathological/wp76_fbx_blend.rs*`, tests `asset-analyze/tests/wp76_fbx_blend.rs*`, `asset-render/tests/wp76_fbx_blend.rs*` | See "76A1 acceptance" | FBX facts not byte-identical after 2 repairs (ship the renderer over a copy of the reader and record it; the lead decides). Any file-system access. A dependency beyond §19.26.13. ruzstd cannot continue across frames: report, do not swap the crate |
| **76A2** SWF + TMX + DXF | analyzer-engineer (second instance) | `asset-analyze/src/{swf.rs, parse/swfraw.rs, tiled.rs, parse/tiled.rs, dxf.rs, parse/dxf.rs}`, `asset-render/src/{swf.rs, tilemap.rs, drawing.rs}`, `asset-analyze/examples/pathological/wp76_swf_tmx_dxf.rs*`, tests `asset-analyze/tests/wp76_swf_tmx_dxf.rs*`, `asset-render/tests/wp76_swf_tmx_dxf.rs*` | See "76A2 acceptance" | Frame-1 pixels differ from the goldens after 2 repairs (the lead decides between a `swf@2` key revision and a fix). Morph pairing beyond the rule. ZWS throughput under the floor (32 MiB within 1.5 s) |
| **76C1** claims, CC0, hidden default | core-engineer | `asset-core/src/index/{build.rs, sync.rs, schema.rs}`, `asset-catalog/src/{analysis.rs (claims only), license.rs, config.rs}`, tests `asset-core/tests/wp76_claims.rs*`, `asset-catalog/tests/wp76_claims.rs*` | See "76C1 acceptance" | Any stored signature changes at upgrade. Any change to the index schema or the cache `user_version`. The O-2 proof fails after 2 repairs |
| **76C2** preview, protocol, cards, viewer sources | core-engineer (after 76C1 merged) | `asset-catalog/src/preview/{source.rs, mod.rs, cache.rs}`, `asset-catalog/src/reader.rs` (connection-taking variants), `assetarium-app/src/{commands.rs, protocol.rs, thumbs.rs, bridge.rs}`, tests `asset-catalog/tests/wp76_preview.rs*`, `assetarium-app/tests/wp76_*.rs*`, fixture JSON regeneration | See "76C2 acceptance" | A DTO change (lead). Any change to manifests, ledger, grouping or IDs. A p95 gate failing after 2 repairs: report per-state profiles and do not merge |
| **76S** MCP text | surface-engineer (after 76C1 merged, when a Rust slot is free) | `assetarium-cli/src/mcp/{mod.rs, read_tools.rs}`, `assetarium-cli/tests/{wp72_mcp.rs (LINE7), wp76_mcp.rs*}` | Line 7 verbatim (§19.26.1); `include_hidden_formats` description; a TXT-only fixture asset is hidden by default and shown with `formats: ["txt"]` or `include_hidden_formats`; the note names `meta, txt, url, xml`; `preview_assets` returns rendered thumbnails for FBX-only and `.blend` fixtures (after 76A1 and 76C2 merge); `just ci-core` | DTO change (lead) |
| **76U** scrubber, OBJ aliases, defaults | ui-engineer (mock from the start; bridge after 76C2) | `src/viewers/raster/{RasterViewer.tsx, rasterMath.ts, SwfScrubber.tsx*, scrubMath.ts*}`, `src/viewers/model/parsers.ts`, `src/stores/hiddenFormats.ts`, `src/api/{mock.ts, mocklib/**, tauri.ts, bridge.ts}`, `src/app/wp72.test.tsx`, `src/app/wp73.test.tsx`, `src/**/wp76*.test.ts*`, `scripts/screenshots.mjs` | See "76U acceptance" | DTO change (lead). Any path that loads SWF, `.blend` or FBX bytes for display other than through `thumb`/`pack` as today |

**76A1 acceptance:**
- `fbx_facts_unchanged`: the facts JSON of every existing FBX fixture (`tests/fixtures/wp41`, the wp41 and wp74 tests) is byte-identical to a golden recorded before the refactor.
- Synthetic FBX writer in test code, emitting binary 7400 (32-bit records), binary 7500 (64-bit), raw and zlib arrays, and ASCII 7.x:
  - a cube with `ByPolygonVertex` / `IndexToDirect` normals and UVs;
  - two materials `ByPolygon` (red/blue probes);
  - a textured quad through `fetch` (centre texel) and through an embedded `Content`;
  - a pentagon (3 triangles);
  - a parent chain (centroid shift);
  - `Lcl Rotation` 90/0/90 with `RotationOrder` 0 vs 5 (different images);
  - `PreRotation`;
  - `UpAxis` 2 upright (probe);
  - a skinned mesh equal to the same mesh without a deformer;
  - `fbx-unity`-style path.
- `deps("fbx")` equals `facts.textures[].lookup`.
- **Hostile FBX:**
  - zlib array claiming 100M elements;
  - length mismatch;
  - depth 10,000;
  - 3M nodes;
  - connection cycle;
  - index out of range;
  - ASCII `*999999999`;
  - each: no escaped panic, < 2 s, RSS < 512 MB.
- **Blend fixtures written in tests**:
  - formats: legacy LE 8-byte (`BLENDER-v300`), legacy BE 4-byte (`BLENDER_V279`), new (`BLENDER17-01v0500`, 32-byte BHeads);
  - containers: uncompressed, gzip, and zstd as Raw_Block frames (RFC 8878), multi-frame plus a skippable frame.
  - Checks:
    - golden facts;
    - a TEST 128×68 with distinct corner colours → render top-left = source top row (flip);
    - no TEST → BLEND placeholder.
- **Hostile blend:**
  - TEST 65535×65535;
  - length mismatch;
  - negative or overlong BHead len;
  - zstd window 2 GiB declared → refused;
  - 1 GB gzip of zeros → truncated at 256 MiB within the bar;
  - 2M empty blocks → capped.
- Determinism: 2 runs and 1 vs 2 threads give identical rasters.
- `cargo tree -i ruzstd` per §19.26.13.
- `cargo test -p asset-analyze -p asset-render`, then `just ci-core` at hand-off.

**76A2 acceptance:**
- **ZWS:**
  - fixtures made with `lzma_rs::lzma_compress` and re-laid out as ZWS;
  - facts equal the CWS twin's except `signature`;
  - frame-1 raster equals the CWS twin's.
- **Hostile ZWS:**
  - declared 128 MiB + 1 → `limit:uncompressed`;
  - declared 1 KiB with a longer stream → exactly 1 KiB decoded;
  - truncated stream → `malformed:lzma`;
  - dictionary 4 GiB with a small output → no large allocation (RSS);
  - 128 MiB of zeros timed in the pathological profile → report the time. If over 1.5 s, set `ZWS_MAX_UNCOMPRESSED` to the largest power of two that fits (≥ 32 MiB) and record it.
- `cargo tree -e features -i swf` shows no `lzma`.
- **Frames** (fixture via `swf::write_swf`, 10 frames):
  - move per frame (x probe);
  - RemoveObject at frame 6;
  - Replace at frame 8 (colour);
  - a 3-frame sprite placed at frame 2 shows its frames 1, 2, 3, 1 at frames 2–5;
  - alpha colour transform;
  - morph ratio 0 / 32768 / 65535 gives red / mid / blue.
- `render_swf` equals the pre-refactor goldens on every WP-72 and WP-74 SWF fixture.
- `sample_frames(10) == 1..=10`; `sample_frames(1000)`: 120 values, first 1, last 1000, strictly increasing.
- `timeline` frame count and rate clamp.
- A 120-frame file at the paint budget: each frame fails alone with `Limit`, < 2 s each.
- **TMX:**
  - isometric 3×2 (64×32): `map_rect` 160×80, diamond probes, a tall tile anchored bottom;
  - staggered x and y, odd and even (3×3 probe sets);
  - hexagonal y with side 16;
  - four `renderorder`s on overlapping tall orthogonal tiles;
  - `tileoffset` (+8, −4);
  - layer and group offsets;
  - infinite isometric with chunks at negative coordinates;
  - flips on isometric;
  - golden TILED v3 facts: orthogonal width and height equal the v2 values.
- **Binary DXF:**
  - one drawing written as ASCII, R12 binary (1-byte codes, with a 255-escaped 1071) and R2000 binary (2-byte codes): equal geometry and pixel-equal renders;
  - facts equal except `encoding` and `binaryCodeWidth`;
  - hostile: a string without NUL, an unknown code, 3M pairs, a chunk length past the end, NaN and inf doubles (dropped as in ASCII).
- Pathological suite for all of the above: no escaped panic, < 2 s, RSS < 512 MB.
- `cargo test -p asset-analyze -p asset-render`, then `just ci-core` at hand-off.

**76C1 acceptance:**
- `claims_o2_repro`: §19.26.11 proof, then `analyze pa` moves pa's signature and pa's copy of the shared PNG gets its facts.
- `claims_upgrade_noop`:
  - an analyzed catalog is synced with the pre-WP-76 marker (test helper), then opened with this build;
  - first sync: `packs_updated` is empty, every `catalog_sig` is byte-identical, the claims count equals the (pack, blob, analyzer) rows, and the flag is `v1`;
  - cache `user_version` stays 2.
- `claims_force`: `analyze pb --force` does not move pa.
- `claims_cancel`: a canceled job claims its finished items only.
- `claims_removed_pack`: the claims of a removed pack are deleted.
- Scale check (QA harness, release): the N1 setup (250k PNG pack plus `deps2k` sharing 2 blobs). `analyze deps2k`, including its closing sync, takes < 5 s (was 17 s), and the big pack is not in `packs_updated`.
- `cc0_guard_v2`: the §19.26.10 must/must-not tables.
- `hidden_formats_config`: absent key → the 4 defaults; `[]` and custom lists unchanged.
- `cargo test -p asset-core -p asset-catalog`, then `just ci-core` at hand-off.

**76C2 acceptance:**
- **`source_choice`:**
  - FBX-only (`fbx` and `fbx-unity`) → Model `fbx`;
  - glb+fbx → glb; stl+fbx → stl;
  - blend (media `source`) → Format `blend`;
  - keys: DXF and TMX `rev_key`, SWF key unchanged, SWF failure key `#swf2`, blend `b3:`.
- **`fbx_thumbnail`:**
  - an FBX-only fixture asset with a texture in `../Textures/` renders;
  - the key changes when the texture changes;
  - a lookup with folders falls back to its final component in the FBX's folder;
  - the 8.3 rule applies;
  - a row-based key equals a byte-based key.
- **`frames`:**
  - `cached_frame` / `frame` write `-s512-f7.png`;
  - per-frame failure memory;
  - a frame not in `sample` → `NotFound`; a non-SWF asset → `NotFound`;
  - `thumbs` jobs never render frames.
- **Protocol:**
  - `f` parse table: 512 and 1024 accepted; 256, 2048 and 1000 with `f` → 400; out-of-sample → 404;
  - the pool coalesces on (asset, size, frame);
  - the bridge passes `f` through.
- **`asset_view_viewer_source`:**
  - blend → raster with `sizes [1024]` and the thumbnail size; a no-thumbnail row → `none` plus a problem;
  - SWF with N ≥ 2 → `view.timeline`; N = 1 → none;
  - TMX width and height = `map_rect`;
  - OBJ with an MTL `WOODTE~1.PNG` → a `files[]` entry with `alias`.
- **`cards_p95`** (release; 200 calls of 200 rows; report p50/p95/max per state):

  | State | Bar |
  |---|---|
  | (a) the first 2 s after open while the background pass runs, on a 40,000-PNG + 4,000-dependency-format synthetic catalog | p95 < 10 ms |
  | (b) a view of only unanalyzed dependency cards (3DS/TMX/TSX/MAT/FBX) | p95 < 10 ms |
  | (c) after the pass | p95 < 10 ms |
  | (d) 250k PNG | p95 < 10 ms |

- `pending_memo`: in state (b), the index is read at most once per generation for those rows (instrumented counter).
- `dto_json_fixtures`.
- `just ci-core`.

**76U acceptance (vitest):**
- `scrubMath`:
  - the interval per sample is `(next − cur) / rate`; the last is `1 / rate`;
  - loop;
  - step and seek map to sample indices;
  - frame size rule (DPR, width);
  - prefetch ≤ 4 ahead with ≤ 2 in flight, canceled on asset switch;
  - `frameUrl` from `backend`.
- The scrubber renders from the mock timeline, play/pause and keys work, and a failed frame keeps the previous image.
- OBJ alias resolver:
  - an alias URL (any case, percent-encoded) → `packUrl(entry)`;
  - a non-alias URL unchanged;
  - an off-base URL still blocked;
  - no alias entries → today's behaviour.
- The hidden-format default and the reset label read `meta, txt, url and xml`; the wp72 and wp73 expectations are updated.
- A `.blend` raster view with `sizes [1024]` picks 1024 at DPR 1 and 2.
- **Screenshots** (mock, then bridge after 76C2), each looked at and described:
  - SWF scrubber mid-play;
  - isometric and hexagonal TMX;
  - binary DXF;
  - a grid with FBX-only thumbnails;
  - `.blend` raster view;
  - OBJ with an 8.3 texture in the 3D viewer;
  - hidden-formats dialog.
- `just ci-ui`.

**Shared files** (one role at a time, never two):
- `asset-catalog/src/analysis.rs`: 76C1 (claims), then 76C2 (fetcher fallbacks for FBX).
- `assetarium-app/src/commands.rs`: 76C2 only.
- `mcp/*`: 76S only.
- `src/api/{mock.ts, tauri.ts, bridge.ts}`: 76U only.
- Lead-only: both `dto.rs` field sets, `types.ts`, `backend.ts`, every `Cargo.toml`, the `lib.rs` registries, `gen_pathological.rs`. `src/api/fixtures/*.json` are written only by the core DTO test.

**Merge order:**
1. 76F (lead).
2. In parallel: 76A1, 76A2, 76C1 (3 Rust worktrees), and 76U on the mock.
3. Merge 76C1, delete its target, then start 76C2 (third Rust slot).
4. Merge 76A1 and 76A2 as each passes (`ci-core` one at a time), deleting each target. Start 76S in the freed slot.
5. Finish and merge 76C2 (its FBX, blend and frame acceptance needs 76A1 and 76A2 merged).
6. Merge 76S.
7. 76U bridge screenshots, then merge 76U.
8. QA-76 on the merged SHA, with nothing else building:
   - O-2 and N1 timings;
   - `cards_p95`;
   - the pathological suite;
   - `just replay-s1` oracles unchanged (identity);
   - `pack` and `thumb` probe tables, including `f`.
9. Eric's Windows checks:
   - **W-76a:** the 8 KayKit FBX-only assets show thumbnails;
   - **W-76b:** `Ninja_Assets_Source.blend` shows its 128×68 thumbnail in the grid and the raster view;
   - **W-76c:** a Kenney SWF with frames plays in the scrubber;
   - **W-76d:** a TXT-only asset is hidden by default and found with the format chip;
   - **W-76e:** an isometric or binary-DXF file if any pack has one.

---

# 3. Open questions for Eric (hard to undo only)

**1. `.blend` stays its own asset (confirm).**
- **(a) As frozen:** every `.blend` keeps its own ID, with ledger media `source`, shown by its embedded thumbnail.
- **(b) Merge** each `.blend` into the model asset with the same stem through a rule pack (`grouping.extensions.model: [blend]`) and `pack regroup`. The `.blend` asset IDs would be tombstoned for good.
- **Recommendation:** (a). KayKit's `.blend` files sit in `SOURCE/` and hold whole kits (`Ninja_Assets_Source.blend`), not one model each, so a stem match would be wrong as often as right.
- **Cheapest disproof:** list the KayKit `.blend` stems against the model stems in the same pack (a `search --formats blend` beside `--formats fbx`). If most match 1:1, ask again.

Nothing else in this WP is hard to undo:
- keys, caches and the claims table are machine-local and expendable;
- analyzer bumps are recomputed;
- the hidden default is a setting;
- no manifest, ledger, grouping or ID changes.

**Decisions I made that are cheap to reverse (for the lead, not Eric):**
- FBX dependency URIs come from `facts.textures[].lookup` instead of an FBX analyzer bump.
- TILED goes to 3, so TMX and TSX cards are pending until re-analysis.
- Claims are written at `analyze_finish`, not per chunk.
- CC0: `no` counts within 6 words (stricter; one documented false negative).
- Hexagonal is drawn.
- `tilerendersize`/`fillmode` are not drawn.
- Two version lookups per session instead of a pool.
- **Frame cache growth:** up to 120 PNGs per SWF viewed (about 10–60 MB at 1024 px). No eviction is added in this WP. If QA-76 shows it matters, frames could go to WebP lossless or an LRU later.

**Memory:** nothing from memory was used, and I have nothing new to suggest saving.

**Next decision for the lead:**
1. Accept or amend §19.26. The points most worth a look are the claims semantics (§19.26.11), the TILED and DXF and SWF bumps, and the key-revision table.
2. Send Q1 to Eric. It does not block 76F, because the frozen default is the reversible option.
3. Commit 76F, then start 76A1, 76A2 and 76C1, plus 76U on the mock.

**Sources (web):**
- [crates.io ruzstd](https://crates.io/api/v1/crates/ruzstd)
- [docs.rs ruzstd StreamingDecoder](https://docs.rs/ruzstd/0.9.1/ruzstd/decoding/struct.StreamingDecoder.html)
- [docs.rs ruzstd FrameDecoder](https://docs.rs/ruzstd/0.9.1/ruzstd/decoding/struct.FrameDecoder.html)
- [docs.rs ruzstd features](https://docs.rs/crate/ruzstd/0.9.1/features)
- [crates.io lzma-rs](https://crates.io/api/v1/crates/lzma-rs)
- [Blender 5.0 core release notes](https://developer.blender.org/docs/release_notes/5.0/core/)
- [blender-asset-tracer header.py](https://git.autourdeminuit.com/autour_de_minuit/blender-asset-tracer/src/branch/main/blender_asset_tracer/blendfile/header.py)
- [FBX binary file format specification (code.blender.org)](https://code.blender.org/2013/08/fbx-binary-file-format-specification/)
- [Autodesk: About Binary DXF Files](https://help.autodesk.com/cloudhelp/2025/ENU/AutoCAD-DXF/files/GUID-FC1C3C69-DBC2-49E4-893A-000D6538C0FE.htm)
- [Tiled TMX map format](https://doc.mapeditor.org/en/stable/reference/tmx-map-format/)
- [Tiled hexagonalrenderer.cpp](https://raw.githubusercontent.com/mapeditor/tiled/master/src/libtiled/hexagonalrenderer.cpp)
