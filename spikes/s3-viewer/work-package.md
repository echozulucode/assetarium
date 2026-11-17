# Work package: WP-S3 — three.js viewer through a Tauri custom protocol (Phase 0, spike S3)

Written by `asset-architect` (Opus 5.5) against `4ecd119`, frozen by the lead 2026-11-17. Lead decisions: path-shaped `pack` scheme accepted for the spike; `tauri-shell/` in scope as an unrun artifact for Eric.

## Decision / uncertainty to retire
Plan §6: the viewer prefers glTF, falls back to FBX and OBJ, has orbit and a clip picker. Does three.js load all three formats and their companions through a custom-protocol handler Assetarium will ship, and does one rigged character play a clip from a **separate** animation file and rotate?
- **Holds:** every row below passes in the container emulation. The decision stays "provisional, Windows pending" until Eric runs the shell.
- **Disproved:** a format cannot load or bind clips through path-shaped URLs after two repairs, or the handler cannot both resolve companions and reject escapes.

## Baseline
- Assetarium `4ecd119`, clean. Pin `three` 0.187.0 and `playwright-core` 1.63.0 as S2 did. Rust 1.97, Node 22, Chrome + SwiftShader, no GPU, no display. Record Chrome version and `Cargo.lock`.
- **Tauri 2 addressing** (docs.rs `Builder::register_uri_scheme_protocol`): Windows serves `http://<scheme>.localhost/<path>` (or `https://` with `use_https_scheme`); Linux and macOS serve `<scheme>://localhost/<path>`. `fetch`/XHR needs `Access-Control-Allow-Origin` = page origin or `*`.
- **Prior art (Iconarium):** `src-tauri/src/preview/protocol.rs` registers `thumb` and `svgfile` with `register_asynchronous_uri_scheme_protocol`, work in `spawn_blocking`; URLs are ID-shaped (`/{id}/{fingerprint}`), used only by `<img>`, no CORS header. `src/api/tauri.ts` `protocolUrl()` switches between `http://x.localhost` and `x://localhost`. CSP allows `http://thumb.localhost` in `img-src` only.

## Scope and non-goals
**Scheme and URL contract (proposal under test):**
- Scheme `pack`, URL `http://pack.localhost/{pack_id}/{pack-relative path, percent-encoded per segment}`. Not `asset` (Tauri's built-in protocol, which puts absolute paths in URLs).
- Path-shaped so the browser resolves `.bin`, `Textures/colormap.png`, `.mtl` and FBX textures relative to the model with no loader hooks.
- Handler crate `pack-proto`: `fn serve(&PackRoots, http::Request<Vec<u8>>) -> http::Response<Vec<u8>>` using the `http` types that `tauri::http` re-exports, so the same code runs in Tauri and in the emulator.
- Handler steps: (1) percent-decode each segment once; (2) reject empty segment, `.`, `..`, `\`, `:`, NUL, leading `/`; (3) join to pack root, `canonicalize`, require `starts_with(canonical root)` else 403, missing → 404; (4) MIME by extension (`glb gltf bin fbx obj mtl png jpg`); (5) GET and HEAD only; (6) `Access-Control-Allow-Origin` = configured page origin.
- No Range support; log any `Range` request (0 expected). Range belongs to audio preview.

**Emulation:** `emu-server` (small Rust binary, `tiny_http`) serves the viewer at `http://tauri.localhost` and `pack-proto` at `http://pack.localhost`; prefer `--host-resolver-rules` so origins have no port, fall back to an explicit port. Page CSP (proposed for Phase 6): `connect-src 'self' http://pack.localhost`; `img-src 'self' blob: data: http://pack.localhost`; `script-src 'self'`.

**Not proved by the emulation:** WebView2 routing of `pack.localhost` to the handler; the real `tauri.localhost` origin and scheme; identical CSP enforcement; async-responder threading and IPC speed; GPU WebGL and frame rate; Windows path semantics (`\\?\` prefix, drive letters, junctions, `::$DATA`, `CON`, trailing dots, 8.3 names).

**Non-goals:** the React app, a clip-picker UI, plan edits, Draco/KTX2, audio.

**Test set** (14 files, one staging call; relative to `C:\resources\game-assets\`). `KA` = `The Complete KayKit Collection v6.1/KayKit Adventurers 2.0`, `KN` = `Kenney Game Assets All-in-1 3.5.0/3D assets/Mini Characters/Models/GLB format`.

| Case | Files | Notes |
|---|---|---|
| glTF rig | `KA/Characters/gltf/Knight.glb` | Skinned, 23 joints, embedded PNG, 0 clips |
| glTF clips | `KA/Animations/gltf/Rig_Medium/Rig_Medium_MovementBasic.glb` | Same 23 joint names, 11 clips; use `Walking_A` |
| FBX rig | `KA/Characters/fbx/Knight.fbx`, `KA/Characters/fbx/knight_texture.png` | Texture path in file is absolute `C:\Files\Work\KayKit\…`; FBXLoader keeps the basename |
| FBX clips | `KA/Animations/fbx/Rig_Medium/Rig_Medium_MovementBasic.fbx` | |
| glTF companions | `KA/Assets/gltf/ammo_crate.gltf`, `.bin`, `engineer_texture.png` | |
| OBJ + MTL | `KA/Assets/obj/ammo_crate.obj`, `.mtl`, `engineer_texture.png` | `map_Kd` relative |
| Kenney animated | `KN/character-male-a.glb`, `KN/Textures/colormap.png` | 2 skins, 32 clips (`walk`), `KHR_texture_transform` |

KayKit pairing: character meshes carry no clips; clips come from `Animations/{gltf,fbx}/Rig_{Medium,Large}/` and pair by identical joint-name sets. Proposal for plan §6: rig signature = hash of sorted joint names; the clip picker offers every file with the same signature.

## Ownership
- Lead: freezes the WP, commits, reviews screenshots, records the decision.
- `core-engineer`, serial, no worktree, owns `spikes/s3-viewer/**`: `pack-proto/` (crate, unit tests, `Cargo.lock`), `emu-server/`, `viewer/` (`index.html`, `viewer.js` with `window.__s3` API: load, clip, setTime, info, dispose; `package.json`, lockfile), `run.mjs`, `tauri-shell/` (unrun), `README.md`, `report.md`, `out/results.json`, `out/requests.ndjson`, `shots/*.png`.
- Model files never go into git or into the repository folder; staging goes straight from the asset folder to the container.

## Acceptance
| Requirement | Test / review | Exact evidence | Result |
|---|---|---|---|
| Loads per format | `run.mjs`, 6 cases, cold and 5× warm | Status ok; load ms (fetch + parse) and first-frame ms, median and max; tris; SwiftShader label | not run |
| Companions via protocol | `requests.ndjson` | Every expected companion requested from `pack.localhost`; 0 responses ≥ 400; 0 `Range`; 0 CSP or CORS console errors | not run |
| Separate-file clip binds | glTF and FBX Knight + `Walking_A` | 0 "No target node found" warnings; joint-name sets equal; clip names listed | not run |
| Clip plays | `mixer.setTime(0)` vs `(0.5)` | `upperarm.l` / `lowerleg.r` world-matrix max \|Δ\| > 1e-3; 2 s of rAF: `mixer.time` advances ≥ 1.5 s; fps recorded | not run |
| Orbit | Mixer paused; Playwright 200 px drag, then wheel | `getAzimuthalAngle()` Δ > 0.3 rad; distance changes; screenshot mean \|ΔRGB\| > 2/255 | not run |
| Dispose | Load → dispose → next, 10 cycles over all cases | `renderer.info.memory` geometries and textures return to empty-scene baseline; programs do not grow | not run |
| Handler security | `pack-proto` unit tests + raw `curl --path-as-is` | `..`, `%2e%2e`, `%2E%2e/`, `..%2f`, `%5c..`, `/etc/passwd`, `C:%5cWindows`, `%5c%5cserver%5cshare`, `//x/y`, `%00`, unknown pack id, symlink inside a temp pack pointing outside: all 403/404, none 200 | not run |
| Encoding | Paths with spaces and dots | 200, bytes identical to source (SHA-256) | not run |
| Eyeball | `shots/`: each case at t = 0 and 0.5, and after orbit | Lead verdict per shot | not run |
| Safety | `git status` | Changes only under `spikes/s3-viewer/` | not run |

## Execution
1. Stage the 14 files with `device_stage_files` to `/mnt/user-data/uploads/game-assets/…`. Pack roots: `kaykit` = `…/The Complete KayKit Collection v6.1`, `kenney` = `…/Kenney Game Assets All-in-1 3.5.0`.
2. In `/tmp/s3` (outputs mount is noexec): `cargo test` in `pack-proto`, `cargo build --release` in `emu-server`, `npm ci`, `node run.mjs`. Reuse Chrome flags from S2's `render.mjs`. Copy sources and small outputs back as S2 did.
3. `tauri-shell/`: minimal Tauri 2 app calling `register_asynchronous_uri_scheme_protocol("pack", …)` → `pack-proto` inside `spawn_blocking`; bundles the same `viewer/` and CSP; pack roots from git-ignored `packs.local.toml`; `?selftest=1` runs every check except the drag and writes `s3-windows.json`. Try `cargo check` once; if webkit2gtk is missing, mark unrun and install nothing.

**Decision rule:**
- §6 holds: every row passes. Record the URL contract, CORS and CSP lines, and rig-signature pairing for Phase 6.
- §6 holds with FBX-clip caveat: FBX clip binding fails after two repairs; FBX shows bind pose only, clips come from the glTF twin.
- Handler design changes: path-shaped URLs cannot pass the security rows → ID-shaped URLs + companion resolver + `LoadingManager.setURLModifier`.

## Stops
More than 20 files to stage or any missing; two failed repairs without new evidence; about 2.5 hours; installing system packages; any write outside `spikes/s3-viewer/` or `/tmp`; network beyond crates.io and npm; any push.

## Handoff
`report.md` labelled "container emulation, SwiftShader", every row passed / failed / not run, plus `results.json`, `requests.ndjson`, `shots/`. Remains for Eric on Windows: `cargo tauri dev` with selftest; drag and confirm azimuth changes; NTFS junction inside a test pack gets 403; note the real page origin and frame rate on his GPU.
