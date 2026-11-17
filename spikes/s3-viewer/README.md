# S3 spike: three.js viewer through a `pack` custom protocol

Container emulation (SwiftShader, no GPU) of Tauri's custom-protocol addressing. See `work-package.md` for the question and `report.md` for results.

Layout: `pack-proto/` (handler crate + unit tests), `emu-server/` (tiny_http emulator of `tauri.localhost` + `pack.localhost`),
`viewer/` (`index.html`, `viewer.js` with `window.__s3`, `cases.json`), `run.mjs` (driver), `tauri-shell/` (unrun Tauri 2 shell), `out/`, `shots/`.

## Run the emulation (Linux container or WSL)
Needs Rust 1.97, Node 22, Chrome. Copy the 13 test-set files into a folder that keeps the pack folder names
(`<ASSET_ROOT>/The Complete KayKit Collection v6.1/...`, `<ASSET_ROOT>/Kenney Game Assets All-in-1 3.5.0/...`); `viewer/cases.json` lists them with SHA-256.
```
(cd pack-proto && cargo test)
(cd emu-server && cargo build --release)
(cd viewer && npm ci && npm run vendor)
node run.mjs --assets <ASSET_ROOT> --emu emu-server/target/release/emu-server
```
Outputs: `out/results.json`, `out/requests.ndjson`, `out/selftest-emu.json`, `shots/*.png`. Build and run outside any noexec mount. The driver creates its symlink-escape fixture under the OS temp dir.

## Run the Tauri shell on Windows (UNRUN; this is the Windows-pending part)
```
cd viewer && npm ci && npm run vendor && cd ..
cd tauri-shell
copy packs.local.toml.example packs.local.toml   (edit: set <ASSET_ROOT> paths; file is git-ignored)
cargo tauri dev
```
Then open the window with `?selftest=1` appended (set `app.windows[0].url` to `index.html?selftest=1` in `tauri.conf.json`); it writes `s3-windows.json` to the working directory.
Also by hand: drag in the canvas and confirm the view rotates; make an NTFS junction inside a test pack pointing outside and fetch through it (expect 403); note `location.origin` and the fps printed by `__s3.play(2000)` in devtools.
