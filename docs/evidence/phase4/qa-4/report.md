# QA-4 report, commit 80ac981 (HEAD verified = 80ac9817622910264aa5056e6a382d555622d28b)

| Step | Result |
|---|---|
| 1 HEAD, just ci-core | PASS: exit 0, 60 test suites, 519 passed / 0 failed; cargo warns of output filename collision for example `replay_s1` (asset-core and asset-catalog) |
| 2 pathological analyze + thumbs | PASS: exit 0, 33/33 files have an analysis row (22 failed-envelope, 9 partial/ok), 15 thumb_failures rows + ERR/placeholder cells, 0 panics, RSS 49.6 MB peak (<512) |
| 3 staged sample, 48 cells twice | PASS: cold 0.95 s, warm 0.11-0.18 s (<2 s); staged sample has only 13 assets in KayKit Adventurers + Nature Kit so 19 staged KayKit packs were added to reach 48 |
| 3 MCP | PASS: preview_assets (48 ids) returns image + text + structuredContent; resource asset/{id}/thumb/128 and /9999 read; unknown URI -> -32602 |
| 4 break | PASS with notes (below) |
| VM pack add x2, analyze, search, show | PASS: single analyze call 6.1 s, cached grows to full, 0 panics; rig signature shared |
| VM thumbs, preview 48 | PASS: thumbs 21.3 s cold; preview 0.17-0.19 s |
| fbx_vs_sibling | numbers recorded (129 fbx, 125 differ, 750 sibling-only pairs, 0 parsed-only) |

Sheets seen: KayKit 48 (chests, quivers, axes, bows, mugs, potions, shields: coloured textured isometric renders on a checker background, numbered 1-48, cell 48 last, 49th slot empty);
mixed 48 from 19 packs (characters, buildings, props, all textured; cell 1 grey untextured Rig/skeleton figure);
Kenney first 48 by handle (every cell a DAE or URL/TXT placeholder icon, correct since those assets are dae-only);
Kenney glb 48 (flat teal/brown/grey blocks, cliff/dock pieces, no textures; colours look material-based, not verified against source);
pathological (25 cells: ERR red tiles, FBX/XML/JSON grey tiles, wav flat line) and symlink-escape (ctrl triangle sliver; escape ERR tile) are synthetic, committed.

## Defects
1. low: preview of a tombstoned asset prints `(not rendered: no_preview:?)`; the reason code is a literal `?`.
2. low: `thumbs` summary counts are not reconcilable with "assets": `1811 assets: rendered 1548, cached 70, placeholders 2004`, and pathological `25 assets ... placeholders 18, failed 30`. Probably per-representation counts.
3. low: example target name `replay_s1` collides in asset-core and asset-catalog (cargo future-hard-error warning in ci-core log).
4. info: `analyze` exits 0 when files go missing mid-run (`missing 13`); no non-zero signal. Re-run recovers.
5. info: pack add on the pathological pack warns `options.mtl is in the manifest but not in the ledger`.
6. info: Kenney Nature Kit groups each format as its own asset (bed, bed-2 fbx, bed-3 glb, bed-4 obj), 1651 assets from 329 models, default rules; Phase 1/3 grouping, not Phase 4.
7. info: FBX is never rendered (`no_preview:fbx`) when it is the only format; gltf is preferred.
8. info: MCP preview_assets for 48 cells inlines a ~1 MB PNG.

## Not run
Mid-run root rename was raced 30 times at 1-9 ms offsets only (runs finish in ~100 ms); no long mid-run case. Full 48-cell "cold" on the VM (the thumbs cache was warm before the first preview). No Inspector (script client over stdio, not rmcp). Peak RSS on VM measured for analyze/thumbs only. VM `$HOME/mnt/assetarium/.transfer/qa4/` still holds my scratch PNGs and the fbx_vs_sibling binary (cannot delete under mnt). Stale-render-key, cache poisoning not tested (FE-4 scope).
