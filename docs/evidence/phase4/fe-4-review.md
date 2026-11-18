# FE-4: fresh-eyes review of Phase 4 at 80ac981

Reviewer: `fresh-eyes-reviewer` (emulated, Opus), read-only, 2026-11-18; nothing reproduced. Recorded by the lead; line numbers refer to `80ac981`. No Critical findings. Fixes in WP-45.

| ID | Severity | Finding | Ruling (WP-45) |
|---|---|---|---|
| H1 | High | A hostile font aborts the process: ab_glyph `draw` allocates `px_bounds` w×h f32 before any check (`asset-render/src/font_sample.rs` 60-62); `catch_unwind` cannot catch an allocation failure, no failure row is written, every later run dies at the same file | Skip glyphs whose finite pixel bounds exceed 2× the cell; add the hostile TTF (generated with fontTools) to `wp42_hostile.rs` |
| H2 | High | Temporary companion failures (missing/changed/locked/offline `.bin`, texture, `.fnt` page) become permanent ERR rows or untextured thumbnails stored under the full key; `thumbs --force` promised by §19.3.3 is missing | A transient flag in `PackView` (Unavailable, Changed, Io): `serve` then neither stores the thumbnail nor records a failure. Add `thumbs --force` (skip remembered failures, delete the key's rows) |
| M1 | Medium | The analysis marker reads every row's `json` on each sync (hundreds of MB at 250k) and is blind to `analyze --force` content changes (`index/build.rs` 325-353, `index/sync.rs` 168-175) | Select `version, created_at` only; add `max(created_at)` to the marker |
| M2 | Medium | Audio decode time and peak memory unbounded when the header lies (rate 0/huge, 1-frame header) (`asset-analyze/src/audio.rs` 131, 333-352) | Cap frames at `max_audio_seconds × clamp(rate, 8000, 192000)`; double the peak block when blocks exceed columns × 64 |
| M3 | Medium | Fetch has no memo and no call cap (1M buffers → 1M opens); shared textures re-read per model; renderer OBJ keeps unbounded `mtllib`/groups/warnings | Memoize per fetcher by resolved key, count bytes once, cap calls at 4096; renderer applies the analyzer's 16-`mtllib` cap and bounds groups and warnings |
| M4 | Medium | About 1 GB peak per thread at the 64 Mpx limit, times the thread count | Thumbnail `max_pixels` 32 Mpx; a process-wide semaphore around decodes above 8 Mpx |
| M5 | Medium | `.fnt` thumbnails keyed by the `.fnt` alone (page PNG change → stale); glTF analysis cached `ok` when a fetch failed transiently | Fonts get an `rk:` key with companions; analysis rows are not written when a fetch failed transiently (H2 flag) |
| L1 | Low | Thumb cache bookkeeping opens SQLite per call; `warm` reads whole files to find hits; `thumbs` table never read | One connection per worker; `metadata` for existence |
| L2 | Low | Renderer reference rules differ from refs/analysis (`..` inside the pack, `:`, percent-decoding, `?`/`#`) | Use `refs::resolve_target` semantics in the renderer |
| L3 | Low | A truncated cached thumbnail is served forever | On decode failure delete and re-render |
| L4 | Low | A FIFO swapped in after the scan hangs a worker (`analysis.rs` 168) | `metadata().is_file()` before `open` |
| L5 | Low | `facet_counts` counts `rigged/animated=false` for non-models and allocates per add | Models only; avoid per-add allocation |
| L6 | Low | Untrusted URI fragments reach the MCP legend via render error text | Fixed reason codes in the legend |

Done well: fetch resolves only manifest entries by key, checks size before allocating and BLAKE3 after reading; analyzers and renderers make no filesystem calls (gltf `import` off); iterative FBX walk with forward-only offsets and no zlib inflation; no DTD/external entities; header dimension checks before decoding; contact-sheet caps.

Not reviewed: `assetarium-app`, UI and viewers, Phase 5 code, `raster.rs` shading, third-party decoder internals, test adequacy, Windows.
