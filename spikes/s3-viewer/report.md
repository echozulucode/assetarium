# S3 report: three.js viewer through a `pack` protocol (container emulation, SwiftShader)

Run by `core-engineer`, 2026-11-17. Assetarium `4ecd119` plus untracked `spikes/s3-viewer/`. Chrome 153.0.8010.12, ANGLE/Vulkan SwiftShader (no GPU), three 0.187.0, playwright-core 1.63.0, Node 22.23.4, Rust 1.97.0, http 1.5.0, tiny_http 0.12.0. Page origin `http://tauri.localhost`, protocol origin `http://pack.localhost` (host-resolver-rules, no ports). The decision stays "provisional, Windows pending".

## Acceptance
| Row | Result | Measured |
|---|---|---|
| Loads per format | pass | 5 models + 2 clip files load; table below |
| Companions via protocol | pass, with 2 notes | 184 pack requests in model/dispose sections, 0 responses >= 400, 0 `Range` in the whole log, every expected file requested, every 200 body length equals file size; 0 CSP/CORS console errors with the repaired CSP (note 1); 76 Playwright `requestfailed net::ERR_ABORTED` (note 2) |
| Separate-file clip binds | pass | Knight glb and fbx + `Walking_A`: 0 "No target node found", 0 unresolved tracks (69 glb, 72 fbx tracks); rig joints 23 = clip-file joints 23, sets equal; 11 clip names listed (Jump_Full_Long ... Walking_C, T-Pose) |
| Clip plays | pass | `upperarm.l` max abs delta 0.871, `lowerleg.r` 1.030 (t=0 vs 0.5), both glb and fbx; 2 s rAF: mixer.time advanced 2.04 s (glb), 2.02 s (fbx); fps 15.3 (glb) and 32.6 (fbx) on SwiftShader |
| Orbit | pass | real mouse drag 200 px: azimuth delta 1.963 rad (all 5 cases); wheel: distance 5.31 -> 4.32 (Knight); mean abs RGB diff after drag 8.2 to 21.0 /255, after wheel 5.7 to 19.0; mixer stayed at 0.5 |
| Dispose | pass with caveat | 10 cycles x 5 cases (50 loads, Knight cases also with clips): geometries 0 after every dispose; textures 1 after every dispose (never grows; baseline before first textured draw is 0); during-load peak identical in cycle 1 and 10 (9 geometries, 11 textures); programs 1 while loaded, 0 after. Strict reading ("back to the empty-scene 0") fails by one texture; the residue is internal to three (it appears after the first textured draw, is not referenced by any material) and I did not identify it |
| Handler security | pass | 5 unit tests + 22 raw `curl --path-as-is` probes + 7 in-page fetch probes: all 403/404 (table below); symlink file and directory escape 403; controls 200 |
| Encoding | pass | spaces and dots in pack and folder names ("The Complete KayKit Collection v6.1", "KayKit Adventurers 2.0"): 13/13 test files served byte-identical (SHA-256); staged copies also verified 13/13 against the sources on the device |
| Eyeball | for lead | `shots/`: per case `-t0`, `-t0.5`, `-orbit` (after drag), `-wheel`. What I see: Knight glb textured (grey armour, red cape, face) and posed differently at t=0 vs 0.5; Knight fbx textured with the same pose change but shinier (Phong) and no cape (note 3); Kenney character textured (green shirt, glasses, yellow shoes) with a different walk pose at 0.5; both crates textured gold with grey clasps, identical at t=0 and 0.5 (static). After orbit all show the side/back view, after wheel closer. Crate glTF and OBJ look the same |
| Safety | not run by me | all writes are under `spikes/s3-viewer/` and /tmp; lead runs `git status` |

## Load timings (ms, fetch + parse + companion textures; first frame adds scene add, fit, render and a GPU sync)
| Case | Tris | Cold load | Cold first frame | Warm load median / max (n=5) | Warm first frame median / max |
|---|---|---|---|---|---|
| knight-glb (embedded PNG) | 5800 | 52.1 | 340.2 | 32.1 / 63.3 | 273.0 / 283.9 |
| knight-fbx (+ texture) | 5800 | 159.0 | 389.5 | 48.0 / 66.9 | 216.5 / 226.5 |
| crate-gltf (+ .bin, png) | 172 | 60.1 | 216.6 | 50.0 / 54.2 | 170.9 / 186.7 |
| crate-obj (+ mtl, png) | 172 | 66.8 | 256.9 | 13.0 / 17.3 | 142.1 / 154.8 |
| kenney-glb (+ colormap) | 723 | 72.9 | 229.4 | 58.7 / 62.9 | 173.8 / 219.9 |
| clips glb (11 clips) | 6916 | 24.3 | | 17.6 / 22.7 | |
| clips fbx (11 clips) | 6916 | 237.1 | | 183.0 / 211.0 | |
"Cold" = first load in a fresh browser (shader compile included in first frame). Server-side latency is localhost; Tauri IPC and WebView2 cost are not measured.

## Security probes (all against `Host: pack.localhost`, `curl --path-as-is`)
403: `/kaykit/..`, `../../etc/passwd`, `%2e%2e/%2e%2e/etc/passwd`, `%2E%2e/`, `..%2f..%2f`, `%5c..%5c`, `C:%5cWindows`, `C:/Windows/win.ini`, `%5c%5cserver%5cshare`, `//x/y`, `/kaykit//x`, `%00`, `file%00.png`, `/kaykit/` (empty segment), `file::$DATA`, `/sec/link.png` (symlink to outside), `/sec/linkdir/secret.png` (symlink dir). 404: `/etc/passwd` (unknown pack), unknown pack id, `%252e%252e` (decoded once to a literal name), directory. POST 405; HEAD 200 with headers and empty body; `Access-Control-Allow-Origin: http://tauri.localhost`. Unit tests add 415 for unknown extension, `CON`, `nul.png`, trailing dot/space, encoded `/`, bad percent-encoding.

## Findings for Phase 6 / plan §6
1. **CSP as proposed does not work; two repairs.** (a) The inline import map is blocked by `script-src 'self'`: fix with the import-map hash in `script-src` (Vite bundling removes the import map entirely). (b) `connect-src 'self' http://pack.localhost` blocks `blob:`; GLTFLoader fetches embedded GLB textures through a `blob:` URL (ImageBitmapLoader), so the Knight glb fails ("Couldn't load texture blob:..."). Fix: `connect-src 'self' blob: http://pack.localhost`. Evidence of the failing run: `out/evidence-run1-wp-csp.json` (101 CSP errors, knight-glb status fail). These are CSP changes, not format failures; the loaders then worked first time.
   Working CSP: `default-src 'self'; script-src 'self' 'sha256-<import map>'; connect-src 'self' blob: http://pack.localhost; img-src 'self' blob: data: http://pack.localhost; style-src 'self'`. In Tauri add `ipc: http://ipc.localhost` to `connect-src` (in `tauri-shell/tauri.conf.json`, unverified).
2. **Playwright reports `requestfailed net::ERR_ABORTED` on 76 pack fetches** (.glb, .bin, .mtl, .fbx) read by three's FileLoader stream reader. The server log shows 200 with the full body, loaders parse them, in-page SHA-256 of the same URLs matches, 0 console errors. Not explained (removing a `Cross-Origin-Resource-Policy` header did not change it; I left that header out). Check in WebView2 devtools.
3. **FBX fidelity:** FBXLoader gives `MeshPhongMaterial` with `FrontSide`; glTF gives `MeshStandardMaterial` with `DoubleSide`. The KayKit cape is a one-sided plane in 84 triangles, so it is culled in the FBX view and the FBX looks shinier. glTF is the right default, as §6 says; for FBX the viewer should force `DoubleSide`.
4. **URL contract works as written:** `http://pack.localhost/{pack_id}/{percent-encoded relative path}` resolves `.bin`, `Textures/colormap.png`, `.mtl` and the FBX texture by the browser with no loader hooks. FBX texture lookup keeps only the basename of `C:\Files\Work\KayKit\...` and found `knight_texture.png` next to the model. OBJ needs the `mtllib` line parsed (done in the viewer), because OBJLoader does not load the MTL itself.
5. **Rig signature pairing holds:** Knight glb joints = clip-file joints (23, sorted-name hash would be equal) for glb and fbx; Kenney uses its own embedded clips (32, `walk` bound, 7 tracks). Sanitized node names lose dots (`upperarm.l` becomes `upperarml`); the signature must be computed on one convention.
6. CORS needs no `Range`, no preflight (simple GET); `Vary: Origin` and ACAO = page origin were enough.

## Decision (WP rule)
**§6 holds**, subject to Windows: every row passes in the emulation. Plan changes to record: the working CSP above; the FBX `DoubleSide` note; the unexplained ERR_ABORTED and one-texture dispose residue as items to re-check on WebView2. Not "FBX-clip caveat" (FBX clips bound first time) and not "handler design changes" (security rows pass with path-shaped URLs).

## Not proved / not run
`cargo check` of `tauri-shell` is unrun: `gdk-3.0` missing (`out/tauri-check.txt`); nothing installed; its `main.rs`, `tauri.conf.json`, capability and icons are therefore uncompiled. WebView2 routing of `pack.localhost`, real origin, async-responder threading, IPC speed, GPU fps, Windows path semantics (`\\?\`, drive letters, junctions, `::$DATA`, `CON`, trailing dots, 8.3) are not covered; the handler has cross-platform rejections for the textual forms but they were only exercised on Linux. Selftest ran in the emulator (`out/selftest-emu.json`) and was not run in Tauri. The WP says 14 files; its table lists 13, all staged.
