# Quick start

Assetarium indexes your game asset packs (3D models, 2D art, audio), shows them in a desktop app, and hands them to game projects through a CLI and an MCP server. This file is for running the prototype on Windows; the step-by-step for your own packs is `docs/runbooks/prototype.md`.

## Prerequisites (as Iconarium)

- Rust via rustup with the MSVC host (`rustup default stable-x86_64-pc-windows-msvc`); the pinned 1.97.0 installs on first build
- Visual Studio Build Tools with "Desktop development with C++" (MSVC, Windows SDK)
- Node.js 20 or newer
- WebView2 Runtime (Windows 11 includes it)
- [just](https://just.systems): `winget install Casey.Just`

## Run

```powershell
just dev          # desktop app: Vite hot reload + Rust backend (installs npm deps on first run)
just dev-ui       # UI only, in a browser, on built-in mock data (no catalog needed)
just install-cli  # assetarium-cli on PATH
just build        # unsigned NSIS installer in target\release\bundle\nsis\ (bundles assetarium-cli)
```

The first `just dev` shows a setup screen: pick the catalog folder (for example `C:\Projects\assetarium-catalog`, created in step 1 of the runbook). The app reads packs in place; it never writes into `C:\resources\game-assets`.

## Gates

```powershell
just ci           # everything, including the Tauri shell crate (Windows only)
just ci-core      # Rust without the Tauri shell (what the Linux build container ran)
just ci-ui        # TypeScript and UI tests
```

## MCP

```powershell
claude mcp add assetarium -- assetarium-cli mcp
# allow imports into one project:
claude mcp add assetarium -- assetarium-cli mcp --allow-import C:\Projects\my-godot-game
```

Read tools are always on; `import_assets` appears only with `--allow-import`, `tag_assets` only with `--allow-tagging`. `preview_assets` returns a numbered contact sheet.

## Where things live

| What | Where |
|---|---|
| Catalog (manifests, ID ledger, tags, kits, audits) | your catalog repo, e.g. `C:\Projects\assetarium-catalog` (commit it) |
| Index, caches, thumbnails, `config.toml`, `roots.toml`, `projects.toml`, logs | `%LOCALAPPDATA%\com.echozed.assetarium\` (machine-local; safe to delete) |
| Packs | wherever they are; `roots.toml` maps pack IDs to folders |

Overrides: `ASSETARIUM_CATALOG`, `ASSETARIUM_INDEX`, `ASSETARIUM_ROOTS`, `ASSETARIUM_LOG=debug`.

## What to check on Windows

`docs/runbooks/windows-checklist.md` lists what could not be verified in the Linux build container (the Tauri build, WebView2, drag-out, the installer, long paths, native timings).
