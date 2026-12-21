# Windows checklist (what only Eric can verify)

Everything below was built and tested in a Linux container without WebKitGTK and on a Linux VM over the folder mount. Items marked "earlier" come from Phases 0–3. Tick them off in `docs/status.md` or tell the lead what failed.

| # | Check | How | Expected |
|---|---|---|---|
| W1 | Full gate including the Tauri shell and libwebp under MSVC | `just ci` | exit 0. If `libwebp-sys` fails to build, say so: contract §19 has a PNG fallback |
| W2 | The app opens on your catalog | `just dev`, pick `C:\Projects\assetarium-catalog` | gallery with thumbnails, facets with counts, search |
| W3 | 3D viewer in WebView2 | select a KayKit character (Knight): drag to rotate; FBX with a cape (two-sided); a textured OBJ; play a clip from a compatible rig (Rig_Medium) | renders, rotates, clip plays |
| W4 | `pack` protocol and the self-test | open `/#/selftest` in the app (dev tools console: `location.hash = "#/selftest"`) | all checks pass; protocol probes return the expected statuses; an NTFS junction inside a pack gives 403 |
| W5 | Drag-out | drag a card into Explorer and into Godot's FileSystem dock | files copied |
| W6 | Copy path, reveal | context menu on a card | Windows paths on the clipboard; Explorer opens on the file |
| W7 | Import from the app into a Godot project | register the project (`assetarium-cli projects add <dir>`), import from the detail panel, then `assetarium-cli sync --check` in the project | exit 0; `git status` shows no asset file |
| W8 | Audio | select a sound effect or music file | waveform, playback |
| W9 | Installer | `just build`, run the NSIS installer | app installs per user; `assetarium-cli` on PATH in a new terminal |
| W10 | Scroll performance | scroll the whole catalog quickly | smooth; search shows first cards fast |
| W11 | Long paths | a pack file path over 260 characters through the viewer, drag-out, reveal and copy path (FE-6 L8: such paths keep the `\\?\` prefix) | works, or note which action rejects the path |
| W12 | Native timings | time `pack add`, `analyze`, `thumbs` on the full collection | record in `docs/status.md` |
| W13 | WP-78 context menus | right-click a card, a related asset, the detail header, the viewer, a pack in the folder tree, a folder, a pack facet, a Packs row, the search box and empty space | our menus everywhere; the WebView menu (Back, Refresh, Inspect…) never appears; the search box shows Cut/Copy/Paste/Select all |
| W14 | WP-78 full-screen preview | select a textured FBX, press Shift+Enter; try presets, plain shading, snapshot, F11, ←/→; then a 16 px sprite at 64× and an SVG | the overlay fills the window; F11 toggles native full screen; the detail panel does not run a second 3D view |
| W15 | WP-78 release dry run | `just updater-key` once; add the two secrets; run the Release dry run workflow; install its artifact | installer works; Settings shows "Check for updates" with the version (docs/runbooks/release.md) |
| W16 | WP-78 remove and re-add on the real catalog | commit the catalog first; Packs → ⋯ → Remove pack… on a small pack; then Add pack… with the same folder and pack ID | no file in the pack folder or the catalog is deleted (`git status` shows only pack.yaml, and nothing after the re-add); same asset IDs after the re-add |
| W17 | WP-78 licences | open the app on the real catalog (or `assetarium-cli pack license --detect-all`) | KayKit 6.1 and the Kenney top folders get CC0-1.0, marked detected; LimeZu shows its licence file to review |
| earlier | Godot `.import` sidecars and GLB texture extraction (issue 17) | import a textured `.glb` with `--dest`, open the project in Godot 4, `git status --porcelain` | no asset file visible to git |
| earlier | NTFS 8.3 short names (issue 19) | `dir /x` in a Godot project; `assetarium-cli import <id> --dest GIT~1/x` | refused |
| earlier | Cold-open time of the CLI at large catalogs (issue 13) | `Measure-Command { assetarium-cli search knight }` on the full catalog | about 1 s or less |
| earlier | Role discovery for the agent team (issue 1) | in a real `claude` session in the repo: `/agents` | the ten roles are listed |
| earlier | Spike S3 Tauri self-test and S5 walk | `spikes/s3-viewer`, `spikes/s5-scale` READMEs | as in the spike reports |
