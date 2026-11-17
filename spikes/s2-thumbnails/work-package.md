# Work package: WP-S2 — Headless 3D thumbnails (Phase 0, spike S2)

Written by `asset-architect` (Opus 5.5), frozen by the lead 2026-11-17. Lead changes: worker is `core-engineer` (Phase 0 roster), and the worker stages its own sample files.

## Decision / uncertainty to retire
Can a renderer with no GPU produce correct 256 px three-quarter thumbnails of KayKit and Kenney glTF fast enough that the CLI and MCP do not depend on the app (plan §6)?
- **A′** = pure-CPU Rust rasterizer: `gltf` crate, z-buffer, Lambert + ambient, base colour factor × texture × `COLOR_0`, `KHR_texture_transform`, bind pose. Replaces A (`wgpu`), which cannot be tested without a GPU.
- **B-emu** = three.js `GLTFLoader` in headless Chrome on SwiftShader. Stands in for B (the app's renderer) and is the visual reference.
- **Proves A′:** passes the checks below on ≥ 196 of 200 models, no defect that repeats across a whole kit, warm p95 ≤ 50 ms.
- **Disproves A′:** a whole format class fails (skinned, texture transform, vertex colour, material colour only) and two repairs do not fix it.

## Baseline
- Assetarium `ecc7cba`, clean.
- Container: Rust 1.97, Chrome with Playwright, Python with numpy and Pillow, 2 vCPU, 7 GB, no GPU. The VM (folder mount, no Rust) runs only `select.py`.
- Record crate versions (`Cargo.lock`), three.js and Chrome versions.

## Scope and non-goals
**On disk (architect checked):**
- KayKit: 4,324 `.gltf`, each with a sibling `.bin` and 1–2 sibling PNGs; 73 character `.glb` outside `Animations/` (skinned, embedded PNGs). No glTF extensions.
- Kenney: 4,885 `.glb`. 40 kits use `GLB format/` with external `Textures/colormap.png` and `KHR_texture_transform`; older kits use `GLTF format/` `.glb` with material colours only; Nature Kit (Classic) is 232 `.gltf` + `.bin`. Skinned characters in Mini Characters, Mini Arena, Mini Dungeon; Blocky Characters and Cube Pets use node animation. Animated Characters ×4 are FBX-only, out of scope.

**Sample (`select.py` in the VM, deterministic):**
- Order: SHA-256 of the NFC, lowercased, `/`-separated relative path; round-robin across sub-packs/kits sorted by name.
- KayKit inventory from `spikes/s1-identity/out/v61.manifest.ndjson`; do not walk the tree.
- KayKit 100: 20 rigged `.glb` (folders `Characters`, `characters`, `Character`, `Mannequin Character`; round-robin across Adventurers, Skeletons, MM4, MM5, MM6, Prototype Bits, Character Animations) + 80 static `.gltf` (exclude `/Animations/`, `/Samples/`, `SOURCE/`, colour-variant folders `Color2`–`Color8`, `green`, `red`, `yellow`).
- Kenney 100: 15 animated (round-robin across the 5 character kits), 5 Nature Kit (Classic) `.gltf`, 80 static `.glb` round-robin across the other kits (`GLB format/` where present, else `GLTF format/`).
- `select.py` reads only each chosen file's JSON header; records `skins`, `animations`, `meshes`, image URIs, `extensionsUsed`, textured or not; resolves every URI relative to the model and rejects `..`, absolute and unresolved URIs. Writes `out/sample.json` and `out/stage-list-NN.txt` (≤ 50 files each).

**Files to stage:** model + `.bin` + each distinct referenced texture. Expected about 355 files, about 8 staging calls.

**View (identical for both renderers, same view and projection matrices):** yaw 45°, pitch 30°, perspective FOV 30°, fit world-space AABB with 8% margin, transparent background, 256 px, 2× supersampling in A′ (time 1× too), light direction (−0.4, 0.8, 0.45), ambient 0.35, bind pose only.

**Non-goals:** `wgpu`, FBX and OBJ, animation, workspace crates, plan changes. A′ outputs an RGBA buffer compatible with `tiny_skia::Pixmap` so Iconarium's `iconarium-catalog/src/sheet.rs` ports in Phase 4.

## Ownership
- Lead: freezes the WP, reviews, commits, records the decision.
- `core-engineer`, serial, no worktree, owns `spikes/s2-thumbnails/**`: `select.py`, `render-cpu/` (crate + `Cargo.lock`), `render-three/` (`package.json`, lockfile, `render.mjs`, `page.html`), `check.py`, `sheet.py`, `README.md`, `report.md`, and small outputs `out/sample.json`, `out/timings.csv`, `out/checks.csv`, `sheet-*.png` (contact sheets of CC0 renders, committed).
- Per-model thumbnails and every model file stay out of git.

## Acceptance
| Requirement | Test / review | Exact evidence | Result |
|---|---|---|---|
| Sample is deterministic | Run `select.py` twice | Identical `sample.json`; 100 + 100; strata 20/80 and 15/5/80; all URIs resolved | not run |
| Robust | Both renderers on all 200 | 0 panics/crashes; every failure is a placeholder with a reason; peak RSS | not run |
| Bounds | `check.py` | Every AABB finite, extent > 0 | not run |
| Silhouette | Alpha mask | Coverage 3%–85% of frame | not run |
| Framing | Alpha bbox | ≥ 4 px from every edge; longest side ≥ 60%; centre within ±10% | not run |
| Texture applied | Textures off vs on | Mean \|ΔRGB\| inside silhouette ≥ 6/255 for textured materials; luminance 0.08–0.95 | not run |
| Matches three.js | A′ vs B-emu | Silhouette IoU ≥ 0.95; mean colour difference ≤ 12/255 where both have pixels | not run |
| Deterministic | A′ twice | Byte-identical PNG | not run |
| Timing | Protocol below | Parse, render, encode, total: median, p95, max per renderer, cold and warm, per pack; triangles per model | not run |
| Eyeball | Lead reviews `sheet-*.png` | A′ and B-emu side by side at 128 px, labelled; failing cells red-bordered; verdict per defect class | not run |
| Safety | `git status` | Changes only under `spikes/s2-thumbnails/`; no model bytes in git | not run |

**Timing protocol:** single thread (`--release`, one worker; Chrome one page, `--renderer-process-limit=1`, note SwiftShader threads). Warm: file in RAM, 1 discarded + 5 timed, median per model. Cold: fresh process per model, 1 run + start-up, reported separately. Phases: parse (bytes → scene, textures decoded), render (rasterize, or `render` + `readPixels`), encode (256 px PNG, lossless WebP, lossy WebP q80; sizes). Median and p95 across models; project a 48-cell sheet at 1 and 2 threads against Phase 4's 2 s warm target.

## Execution
1. VM: `python3 select.py "$HOME/mnt/game-assets" out/`. Stage each `stage-list-NN.txt` into the container (`mcp__remote-devices__device_stage_files`, Windows paths under `C:\resources\game-assets\`) → `/mnt/user-data/uploads/game-assets/…`.
2. Container: `cargo run --release` in `render-cpu` with `--sample`, `--root /mnt/user-data/uploads/game-assets`, `--out work/cpu`, `--timings out/timings.csv`.
3. Container: `npm ci && node render.mjs …` → `work/three`, appends to `timings.csv`.
4. `python3 -I check.py … > out/checks.csv`, `python3 -I sheet.py …`, then `report.md`.

**Decision rule:**
- A′ adopted: checks pass and warm p95 ≤ 50 ms.
- A′ adopted with per-blob cache and batch prefill: checks pass and p95 50–200 ms.
- Both: A′ fails one class after two repairs; A′ renders what it handles, B fills the cache when the app runs, CLI shows publisher `contents.png` or a placeholder meanwhile.
- B adopted: A′ fails broadly; re-test `wgpu` on Windows in Phase 4.

**Cannot be concluded here:** GPU/`wgpu` speed and correctness; WebView2 three.js speed on Eric's GPU (SwiftShader is an upper bound); native Windows I/O; high-poly or pathological models; FBX-only items.

## Stops
- More than 450 files to stage, or any URI rejected or missing: report the list and stop.
- More than 10 models fail in one stratum on both renderers (loader or sample bug).
- Two failed repairs on a class without new evidence.
- About 3 hours of engineer time.
- Any write outside `spikes/s2-thumbnails/` (and the container scratch area), any model file in git, network beyond crates.io and npm, any push.

## Handoff
`report.md` with every number from the table, labelled "container, CPU, no GPU"; `checks.csv`; the sheets; rows passed / failed / not run. Lead records the A′/B decision and proposes the plan §6 and §9 changes.
