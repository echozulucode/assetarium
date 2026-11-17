# S2 report: headless 3D thumbnails (container, CPU, no GPU)

Baseline `ecc7cba`. Rust 1.97.0; crates `gltf =1.4.1`, `image =0.25.10`, `webp =0.3.1` (libwebp-sys 0.9.6), `serde_json =1.0.154` (see `render-cpu/Cargo.lock`). three.js 0.187.0, playwright-core 1.63.0, Chrome for Testing 153.0.8010.12, ANGLE on SwiftShader (Vulkan). 2 vCPU, 8 GB. Sample: 200 models, 369 files staged (WP limit 450), no URI rejected or missing.

## Acceptance
| Requirement | Result | Evidence |
|---|---|---|
| Sample deterministic | pass | `select.py` twice, identical `sample.json`; 100+100; strata 20/80 and 15/5/80; all URIs resolved |
| Robust | pass | 0 panics, 0 placeholders on 200 models for A' and B-emu. A' peak RSS 40 MB warm, 28 MB median / 37.5 MB max per cold process. B-emu RSS not measured |
| Bounds | pass | A' and B 200/200 finite, diagonal > 0 |
| Silhouette 3-85% | 198/200 | ids 26, 86 (KayKit Hill_Cliff_Tall_A Outer/InnerCorner_Color1) cover 0.45-0.6%; same in B-emu |
| Framing | 183/200 | 17 fail in both renderers (see below); repaired to 199/200 in A' with `--fit-verts` |
| Texture applied | pass | 183 textured models, mean abs delta 14.3-91.6 (>= 6); 17 untextured n/a. Luminance 200/200 in 0.08-0.95 |
| Matches three.js | IoU 200/200 (min 0.982, median 0.9998); colour 198/200 (median 0.28/255) | ids 138 (Mini Arcade air-hockey) 19.6 and 157 (Tower Defense tile-river-corner) 18.8 exceed 12 |
| Deterministic | pass 200/200 | A' twice: pixels identical and IHDR+IDAT+IEND byte-identical. The sandbox appends a C2PA `caBX` chunk to PNGs it writes, so whole-file bytes differ; `check.py` ignores ancillary chunks |
| Timing | see below | |
| Eyeball | for the lead | `sheet-01..10.png`, A' left, B-emu right, 128 px, red border on failing cells |
| Safety | not run | `git status` is the lead's. Only `spikes/s2-thumbnails/` was written; no model bytes in the repo |

A' models passing every own check: 181 of 200 baseline; 17 fail framing (and 2 of them silhouette). Counting against the "196 of 200" rule, baseline A' fails the rule on the WP's framing definition; with the fit repair it passes 199/200 on framing and 198/200 on silhouette (the two thin cliff pieces fail in both renderers).

## Timing (ms; median / p95 / max; single thread, container)
Warm = file bytes cached, 1 discarded + 5 timed, median per model. Cold = fresh process per model (B-emu includes Chrome launch). Phases: parse (bytes to scene, textures decoded), render (A': flatten + raster + resolve; B: scene setup + render + readPixels + downsample), encode.
| renderer | mode | pack | parse | render | PNG | WebP lossless | WebP q80 | total (all) | wall |
|---|---|---|---|---|---|---|---|---|---|
| A' ss2 | warm | all | 1.8/6.1/9.4 | 7.3/15.6/26.9 | 0.3/0.4/0.6 | 35.5/52.2/73.5 | 5.1/7.0/9.1 | 52.3/77.6/100.6 | |
| A' ss2 | warm | KayKit | 5.3/6.3/9.4 | 7.1/13.8/16.3 | 0.3/0.4/0.5 | 35.7/52.7/68.5 | 5.0/6.3/7.8 | 55.3/75.7/95.2 | |
| A' ss2 | warm | Kenney | 0.5/1.6/2.1 | 7.4/16.9/26.9 | 0.3/0.4/0.6 | 35.3/51.9/73.5 | 5.1/7.2/9.1 | 50.6/77.6/100.6 | |
| A' ss1 | warm | all | 1.8/6.2/9.4 | 2.9/5.5/7.7 | 0.3/0.4/0.6 | 36.5/54.5/73.6 | 4.3/5.7/6.5 | 46.2/70.9/88.8 | |
| A' ss2 | cold | all | 3.0/7.8/13.2 | 10.3/19.6/27.4 | 0.3/0.5/1.5 | 42.4/61.3/79.0 | 5.4/7.8/9.1 | 62.0/91.6/110.6 | 66/97 |
| A' ss2 | cold | KayKit | 6.6/8.5/13.2 | 10.8/18.5/22.1 | | | | 66.8/92.3/99.7 | 71/97 |
| A' ss2 | cold | Kenney | 0.8/2.7/3.4 | 9.2/20.7/27.4 | | | | 56.8/91.1/110.6 | 61/96 |
| B-emu | warm | all | 9.2/16.4/24.3 | 78.7/128.4/218.6 | 2.0/2.8/3.7 | 4.3/5.8/7.1 | 6.5/8.1/9.3 | 103.7/155.2/251.0 | |
| B-emu | warm | KayKit | 14.2/17.3/24.3 | 93.3/156.8/218.6 | 2.1/3.1/3.5 | 4.3/5.8/6.6 | 6.5/7.7/9.2 | 121.5/186.7/251.0 | |
| B-emu | warm | Kenney | 4.9/8.5/10.6 | 53.9/76.6/90.0 | 1.8/2.5/3.7 | 4.3/5.8/7.1 | 6.7/8.4/9.3 | 71.9/97.4/112.8 | |
| B-emu | cold | all | 19.5/29.9/48.1 | 120.5/190.5/318.7 | 3.3/5.5/7.5 | 4.8/7.7/11.3 | 7.0/10.6/13.0 | 157.1/239.1/379.1 | 551/662 |

Full per-pack and ss1 rows: `python3 -I timings.py out/timings.csv`.
- A' warm p95: parse+render+PNG 19.3 ms; with the lossless WebP encoder as well 77.6 ms. The 35 ms lossless WebP (libwebp, default effort) is the only phase that breaks 50 ms; the PNG encoder is fast (fast compression preset). B-emu's canvas WebP at quality 1.0 may not be truly lossless; sizes in `timings.csv`.
- ss1 (no supersampling) cuts render from 7.3 to 2.9 ms median.
- Triangles per model: median 287, p95 6,164, max 12,314.
- 48-cell sheet projection (mean per model): A' ss2 0.54 s at 1 thread and 0.27 s at 2 with PNG only (2.41 s / 1.20 s with all three encoders); B-emu 4.2 s / 2.1 s. Phase 4 target 2 s warm: A' meets it with PNG, or with lossy WebP; B-emu does not.
- SwiftShader uses its own worker threads; `--renderer-process-limit=1` limits renderer processes only. B-emu numbers are an upper bound for a real GPU.

## Defect classes on the sheets
1. Framing rule (17 models, both renderers): the WP fits the world AABB corners, so objects with a big empty AABB or an off-centre silhouette fail "longest side >= 60%" or "centre within 10%" (e.g. id 44 floor_foundation, 83 park_wall_entry, 127 road-slant-high, characters with extended arms). Not a rasterizer defect. Repair tried (one): fit the camera to the projected vertices and re-centre (`--fit-verts`): 16 of 17 fixed, A' vs B-emu unchanged (IoU/colour still pass except the 2 colour cases). Remaining: id 86.
2. Thin slivers (ids 26, 86, KayKit Hill_Cliff_Tall_A corners): only edge slivers visible in both renderers. Cause not investigated (suspect single-sided faces or degenerate pack data); needs a look at the source model, not at A'.
3. Texture minification (ids 138, 157): A' samples mip level 0 with the sampler's NEAREST mag filter and has no mipmaps, so high-frequency colormap regions differ from three.js's mipmapped result. Hypothesis, not verified; not repaired.
4. No other visible defects: skinned characters at rest pose, KHR_texture_transform, vertex colours, material-colour-only Nature Kit Classic, unlit materials all match. Blend/mask paths are implemented but only lightly exercised (smoke.glb id 158 looks right).

## Decision by the WP rule
Checks: 181/200 clean on the WP's literal framing rule, 199/200 framing with the fit repair; warm p95 19.3 ms (parse+render+PNG) or 77.6 ms with the lossless WebP. Rule reading: A' passes in spirit (no format class fails, 0 crashes, matches three.js, deterministic), but strictly it needs (a) the lead to accept the framing-fit amendment (the rule as written fails 17) and (b) a choice of encoder: PNG or lossy WebP gives p95 <= 50 ms; lossless WebP puts it in the 50-200 ms band (per-blob cache and batch prefill). Recommended: adopt A' with the vertex-fit framing, PNG (or lossy WebP) in the cache; keep B-emu only as a reference.

## Not concluded / not run
GPU or `wgpu` speed; WebView2; native Windows I/O; pathological or high-poly models; FBX-only items; B-emu RSS; `git status` safety row (lead). Deviations: cargo target dir is `/tmp/s2-target` and `node_modules` is in `/tmp/s2-three` because the outputs mount is noexec and has no symlinks; files were staged with `device_stage_files` (copying a tar into the repo dir was refused as unwanted); B-emu downsample averages in sRGB while A' averages in linear; A' and B-emu ignore emissive; skinned meshes use node transforms at bind pose.
