# Lead brief: WP-71 and WP-72 (2026-11-20)

Source: Eric's feedback on his first Windows run (app + MCP), 2026-11-19/20. Facts below were measured by the lead on his machine's data (index/cache snapshots, read-only) and the retired asset-index reports. No asset files were copied into the repository.

## WP-71: fixes from the first trial

### A. Thumbnail and analysis jobs slow down quadratically in the app
- Measured on KayKit (5,676 assets, 3,931 distinct render keys): thumbnails per minute 2,568 → 1,051 → 726 → 559 → 211 → ~70; 0 failures.
- Cause 1: the app runs `PreviewService::warm` (crates/asset-catalog/src/preview/mod.rs ~889) and `analysis::analyze` in 2 s chunks (`JOB_CHUNK`, crates/assetarium-app/src/commands.rs:138; loops at commands.rs ~1740-1770 and commands/catalog_admin.rs ~700-760). Each chunk re-runs the pack search and walks `ids` from index 0, calling `prepare()` + a cache stat for every already-done asset before reaching new work. As the cache fills, each 2 s chunk does less new work.
- Cause 2: `[profile.dev.package."*"] opt-level = 2` only covers non-workspace crates; `asset-render`, `asset-analyze` and `asset-catalog` build at opt-level 0 under `just dev`.
- Wanted: chunks resume where the previous one stopped (a cursor/offset carried between chunks, or a pending list computed once per job); progress `done` is monotone over the whole job; dev builds optimize the rendering/analysis crates (keep debug line tables). Same fix for analysis. CLI behaviour (single call, no budget) must not regress; the `--budget-secs` resumable contract (exit 6) must still hold.

### B. Rig compatibility (MCP feedback: "Medium animation files have a different rig signature from the base model")
- `rig_signature` (crates/asset-analyze/src/rig.rs) = BLAKE3 of the sorted, deduplicated joint names. It is exact-set equality.
- Data: `Mannequin_Medium` (glb and fbx) has 21 joints; the `Rig_Medium_*` animation files have 23; the difference is exactly `handslot.l`, `handslot.r` (the model lacks them). `Mannequin_Large` has all 23 and matches the 99 `rig:aa3d…` assets exactly. Joint order differs between files; the sorted signature already ignores order.
- Wanted: a compatibility relation between a model and animation assets beyond exact signature: `exact`, `compatible` (one joint set is a subset of the other; list the joints missing on each side), `incompatible`. Bone names only (no proportions). Surface it in asset details (core DTO), MCP (`get`/details and wherever rig matches are listed, e.g. "animations for this model"), and the app's detail panel. Do not change `rig_signature` or any identity.

### C. Licence
- The pack has `license_id = NULL`; Add pack's licence field is optional and was left blank. KayKit ships a `License.txt` (CC0) at the pack root; LimeZu and Kenney have licence files too.
- Wanted: preflight (add pack, add from listing, update) detects licence files near the pack root (names like LICENSE*, License.txt, *license*.pdf/txt, read-me mentioning a licence) and reports the candidate files plus a suggested SPDX id only when the text is unambiguous (e.g. CC0 1.0 wording). The UI pre-fills but the user confirms; never silently set. Add a way to set or change the licence of an existing pack (catalog `pack.yaml` edit through asset-catalog, GUI Packs → Edit…, and a CLI command). MCP output says "license not recorded" when null instead of omitting it.

### D. MCP: import tool absent
- `import_assets` is registered only with `--allow-import`. Wanted: the server's instructions (and the tool list response where appropriate) say that importing is disabled and which flag enables it, and likewise for tagging.

## WP-72: previews for more formats, format list

Census from the retired asset-index reports (Kenney All-in-1 3.5.0 unless noted):

| Format | Count | Where | What it is |
|---|---|---|---|
| svg | 5,045 | 2D packs "Vector" folders | SVG vector art |
| stl | 1,319 | 3D kits | mesh (binary and ASCII both possible) |
| swf | 191 | about one per 2D pack | Flash vector sprite sheets exported by Kenney |
| mat | 60 | Mini Car Kit, Nature Kit (Classic), Space Kit (Legacy), under `Models/FBX format/Materials/` | **Unity YAML material** (`%YAML 1.1`, `--- !u!21`, `Material:` with `m_SavedProperties` → `m_TexEnvs` (`_MainTex` with `m_Texture: {fileID, guid}`), `m_Floats` (`_Glossiness`, `_Metallic`…), `m_Colors` (`_Color`, `_EmissionColor` as `{r,g,b,a}`)). About 2 KB each. |
| tmx (+ tsx) | 20 (+13) | 1-Bit Pack, Tiny Dungeon/Town/Ski/Battle, Pico-8, Sketch Town, Scribble Dungeons, Monochrome Pirates… | Tiled maps; tilesets embedded or external `.tsx` referencing a PNG |
| 3ds | 8 | Archive/Pre-rendered Models (up to 3.4 MB) | Autodesk 3DS chunk format |
| dxf | 0 found | — | AutoCAD exchange; still wanted, lowest priority |

Wanted:
- Thumbnails (and analysis facts where useful) for each format through the existing analyzer + `asset-render` pipeline, with the existing hostile-input limits, catch-unwind isolation and failure memory.
- Viewers in the app's detail panel: 3D for STL and 3DS (three.js 0.187.0 ships `STLLoader` and `TDSLoader`; textures only through the `pack` protocol); a large rasterized image (zoomable) for SVG, SWF frame 1, TMX map, DXF drawing, and the MAT swatch with its property table.
- **SVG must never be served raw to the web view** (it stays 415 in `mime_for_ext`); render with resvg/usvg **0.48.1** (Iconarium's pinned version; tiny-skia 0.12.0, fontdb 0.24.0), with external resources disabled and system fonts loaded once and lazily.
- SWF: parse with a pinned crate (e.g. Ruffle's `swf`), render frame 1 statically (shapes with solid/gradient fills, bitmaps via JPEG/PNG/lossless tags, sprites placed on frame 1). No ActionScript, no playback.
- TMX/TSX: orthogonal maps first (CSV/base64, zlib/gzip; zstd optional), flip flags; isometric/hex may fall back to a placeholder with facts. Tileset images resolved inside the pack only.
- MAT (Unity): swatch rendered as a shaded sphere from `_Color`, `_EmissionColor`, `_Metallic`, `_Glossiness`; texture only if it can be resolved inside the pack (Unity GUIDs via sibling `.meta` files), otherwise colour only. Facts: shader ID, colours, floats, texture refs.
- DXF: ASCII DXF, 2D entities (LINE, LWPOLYLINE, POLYLINE, CIRCLE, ARC, ELLIPSE, SPLINE as polyline, INSERT of blocks, 3DFACE as wireframe); binary DXF may be a placeholder.
- Media/kind mapping for the new extensions in asset-core, so they become assets of a sensible media (svg → image/vector, stl/3ds → model, swf → image/vector, tmx → tilemap, tsx → companion of its tmx or tileset, mat → material, dxf → drawing or model). Changing the media of an extension changes grouping; say in the contract whether existing catalogs need a re-index and what happens to existing asset IDs (IDs are minted once and kept; the ledger must keep them).
- Format facet/list sorted alphabetically (case-insensitive) everywhere it is shown (app facet, CLI listing if any, MCP facet output).
- "Hidden formats": a setting (machine-local config, default `["url", "xml"]`) that excludes those formats from browse/search results unless the user explicitly selects them in the Format filter. The app shows that formats are hidden and lets the user change the list. MCP search applies the same default with a way to override.

## Constraints (unchanged)
Never write under `C:\resources\game-assets`, Iconarium or agentic-toolbox. No asset files in the repository; build test fixtures synthetically. Pin exact versions of any new dependency. No paid API calls. Commit locally only.
