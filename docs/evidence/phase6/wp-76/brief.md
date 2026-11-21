# Lead brief: WP-76 (2026-11-20 evening)

Source: Eric's reply after trying the 51c3128 bundle ("looking really good. yes, proceed"), plus the gaps the lead listed (WP-72 limits, issue 31) and QA-9 follow-ups (issues 32-34). Facts were measured by the lead on read-only copies of Eric's files. No asset files are in the repository.

## A. Eric's new requests

1. **`.txt` hidden by default.** Default hidden formats become `["meta","txt","url","xml"]`. This applies only when `config.toml` has no `[search] hidden_formats` key. TXT files stay in manifests and in the index: licence detection reads `License.txt`, and `LicenseInfo.file` must be a manifest file. Update the MCP instruction line 7 wording ("by default meta, txt, url and xml"), the UI reset label, and the tests.
2. **FBX thumbnails.** FBX-only assets get a placeholder today (`PreviewSource` model order "… > (fbx placeholder)"). The app's 3D viewer already opens FBX through three.js FBXLoader.
   - Add FBX geometry reading to the CPU renderer:
     - binary FBX (v7.x; 32-bit and 64-bit node records, including arrays compressed with zlib through flate2) and ASCII FBX;
     - Geometry nodes: Vertices, PolygonVertexIndex with polygon fan triangulation, LayerElementNormal / UV / Material (mapping and reference modes);
     - Model nodes with Lcl Translation/Rotation/Scaling and PreRotation, RotationOrder and the parent chain through Connections (OO/OP);
     - Material DiffuseColor; Texture to Video RelativeFilename/FileName resolved through the catalog fetcher (8.3 rule included);
     - GlobalSettings UpAxis and UnitScaleFactor;
     - skinned meshes drawn in bind pose.
   - `asset-analyze` already parses FBX for facts (bones and clips). Reuse its node reader. Do not duplicate it.
   - Limits as for the other formats: node depth and count, array lengths checked before allocating, a cap on inflated size, triangles, and the §19.25.4 bar.
   - Add `fbx` to the model order after `stl`. A glb/gltf/obj representation stays preferred.
   - Render keys must cover fetched textures (`rk:` with (uri, blob) pairs, as for 3DS).
   - KayKit has about 8 FBX-only assets; Kenney about 5,250 FBX files.
3. **`.blend` preview.** Blender stores a thumbnail in a `TEST` block: int32 width, int32 height, then RGBA rows, bottom-up.
   - Measured on Eric's `Ninja_Assets_Source.blend` (Blender 3.0, header `BLENDER-v300`, uncompressed): TEST 128×68.
   - Blender ≥ 3.0 may write zstd-compressed files (magic `28 B5 2F FD`). Older files may be gzip.
   - Blender 4.x+ may use the new header `BLENDER17-01v0500` (17-byte header, 64-bit block headers). Support both header layouts.
   - Add an analyzer `blend` (facts: version, pointer size, endianness, compressed kind, thumbnail size, and block counts by code, capped) and a renderer that returns the embedded thumbnail, scaled.
   - There is no 3D view. The viewer kind is `raster` (the thumbnail).
   - Use a pure-Rust zstd decoder with an output cap. `ruzstd =0.9.1` was named earlier; verify the latest stable version and its licence, and decide.
   - `.blend` stays visible (lead recommendation, given to Eric).
   - Media: §19.25.1 index-only table rule. Ledger media for blend is whatever grouping gives today (check `media_for_ext`; KayKit's `.blend` are in `SOURCE/` folders and index as media `source`?). Do not change grouping.

## B. Gaps from WP-72 (issue 31) that the lead offered and Eric accepted

4. **SWF animation as a frame scrubber.**
   - Render frames 1…N through the display list (PlaceObject/PlaceObject2/3 with move and replace, RemoveObject, ShowFrame; sprites advance on their own timelines; colour transforms and ratio for morph shapes).
   - Sample at most 120 frames: all of them when N ≤ 120, else evenly spaced.
   - Viewer: a scrubber with play/pause at the file's frame rate, using pre-rendered PNG frames served through the `thumb` protocol (a frame index parameter, sizes 512 and 1024, render on demand, cached).
   - Never load SWF bytes into the web view. No ActionScript.
   - Paint budget per frame as in WP-74A.
5. **LZMA SWF (ZWS).** Decompress with a decoder whose output is capped at the declared length and ≤ 128 MiB, or refuse. The current swf crate path uses lzma-rs with no cap.
6. **Isometric and staggered TMX.**
   - Isometric: diamond projection.
   - Staggered: x/y axis, odd/even index, as Tiled does it.
   - Hexagonal may stay a placeholder if it costs too much. Say which.
   - Render order, tile offsets (`tileoffset`) and the `renderorder` attribute.
7. **Binary DXF.** The sentinel `AutoCAD Binary DXF\r\n\x1a\0`, group codes as 1 or 2 bytes by version, typed values. Reuse the ASCII entity pipeline. Text entities may stay skipped (no fonts).
8. **Short-name textures in the OBJ 3D viewer.** The thumbnail already resolves `WOODTE~1.PNG` (WP-74C D2, `PackView::with_aliases`). The viewer's `files[]` for OBJ must list the alias → resolved packPath, so three.js MTLLoader's URL modifier finds it. Follow the 3DS pattern (WP-73).

## C. QA follow-ups

9. **Issue 32 / QA-9 D-1.** In `get_cards`, memoise an empty dependency-format version per generation, and reuse one index session and one cache connection for version lookups within a call (or a small pool). Target: 200 rows p95 < 10 ms in every state, including the first seconds and unanalysed dependency formats.
10. **Issue 33.** Widen the CC0 negation guard:
    - a negation within 6 words, still stopping at the sentence end, where a full stop followed by a newline also counts as a sentence end;
    - `doesn't`, `does not`, `never`, `isn't`;
    - negation also blocks "creative commons zero";
    - scheme-less foreign URLs (`host.tld/…cc0…`).
    
    Every existing true positive must still pass.
11. **Issue 34.** Analysing one pack must not change another pack's index signature merely because they share a blob. Scope the analysis marker so that only the packs whose rows were written in this job, or whose blobs' rows changed, are re-synced. Prove it with QA-9's minimal repro (`n1.txt`).

## Constraints (unchanged)

- Never write under `C:\resources\game-assets`, Iconarium or agentic-toolbox.
- No asset files in the repository; fixtures are synthetic, generated in tests.
- Pin exact versions.
- No paid API calls.
- Commit locally only.
- No manifest, ledger, grouping or ID change unless the contract says why and Eric agrees.
- Lesson 25: parallel worktrees must not share one CARGO_TARGET_DIR, because same-named workspace artifacts overwrite each other. Give each worktree its own target dir and remove it at merge. Disk is limited (about 25 GB free).
