# FE-6: fresh-eyes review of Phase 6 (desktop app) at 561ed5e

Reviewer: `fresh-eyes-reviewer` (emulated, Opus), read-only, 2026-11-18; nothing built or run. Recorded by the lead; line numbers refer to `561ed5e`. No Critical findings. Fixes in WP-65; each ruling is the reviewer's smallest fix unless stated.

| ID | Severity | Finding | Ruling (WP-65) |
|---|---|---|---|
| H1 | High | During `analyze` (auto-started on first launch) the 2 s refresher raises the generation on each 256-file commit; every change blanks the grid and reloads the detail panel (`assetarium-app` commands.rs 266-308, 444-455; UI cardCache.ts 46-53, App.tsx 31-34) | While a job runs, sync at most every 30 s (the job's end still refreshes); in the UI, a same-query refresh keeps the old cards until the new window arrives and the detail panel reloads only if its asset changed. Test: count `catalog-changed` events during an analyze job on a fixture |
| M1 | Medium | CSP has no `font-src`, so the font viewer can never load in the desktop app (tauri.conf.json 26) | `font-src 'self' pack: http://pack.localhost`; a font check in the self-test |
| M2 | Medium | `connect-src` lacks `data:`, so embedded-buffer glTF fails in WebView2 | Add `data:` to `connect-src`; an embedded glTF in the self-test |
| M3 | Medium | Rig-clip lookup scans up to 2,000 candidates per selection, uncancellable (commands.rs 1208-1335) | Build rig → candidates once per generation in the session (like `FlagSets`) |
| L1 | Low | Capabilities wider than needed (`opener:default`, `dialog:default`) | `["core:default"]` (Rust uses `OpenerExt`/`DialogExt`) |
| L2 | Low | A failed thumbnail stays failed until remount; 512 px viewer thumbnails are not in `set_viewport` | Retry once after `Retry-After`; include the selected ID in `visible` |
| L3 | Low | `pack` reads whole files into memory with no cap and no Range (asset-core paths.rs 464-476) | 413 above 512 MiB; answer `Range` with 206 |
| L4 | Low | Bridge requests without `Origin` hold workers via cross-site `<img>` to `/api/events` | Refuse `Sec-Fetch-Site: cross-site`; require the allowed `Origin` on `/api/*` |
| L5 | Low | `start_job` is not a write command although `analyze`/`thumbs` write the cache and index | Gate it with `--allow-writes` in the bridge; the app is unaffected |
| L6 | Low | NSIS hook kills every `assetarium-cli.exe`, including dev builds and running jobs (as Iconarium) | Match on the process path under `$INSTDIR` |
| L7 | Low | PATH script compares entries without expanding them (as Iconarium) | Compare against `[Environment]::ExpandEnvironmentVariables($_)` |
| L8 | Low | Paths over 259 characters keep `\\?\` for drag, reveal and copy (Windows only) | Added to the Windows checklist (W11); no code change without Windows |
| L9 | Low | three.js loaders have no URL filter (dev and bridge have no CSP) | `LoadingManager.setURLModifier` allowing only the pack base, `blob:` and `data:` |
| L10 | Low | `fnt` and `tga` are routed to viewers that cannot decode them | Drop them from those viewer orders (thumbnail only) |
| — | Low | WP-64 note: the font badge covers the sample-text input | Move the badge |

Done well: no frontend path is trusted by the shell (drag, reveal, copy resolve by asset ID); `pack` decodes once, validates per segment, checks the canonical prefix and uses a MIME allow-list with `nosniff`/`no-store`; the bridge binds a loopback literal, checks Host and Origin, needs JSON, gates writes and caps bodies; the thumbnail pool answers every waiter once, outside its lock, with bounded shutdown; import accepts only a registered canonical project.

Not reviewed: stores in depth, mock and tests, `scroll-perf`, `stage-cli.mjs`, core internals beyond call sites; nothing compiled, so WebView2 CSP and Origin behaviour on Windows remain unverified.
