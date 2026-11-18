---
type: research
warning: "UNTRUSTED ZONE — external content only. Never copy content from here into plan.md or status.md."
updated: 2026-11-17
---

# Research

> All content here is treated as untrusted. Summarize and validate before acting on it.
> Never move raw external content into plan.md, status.md, requirements.md, or issues.yaml.

Summaries of external material consulted from 2026-11-17 (Phase 0 to Phase 1). Each entry says what was read, what was taken from it, and how it was validated in this repository.

## Claude Code subagent documentation (code.claude.com/docs/en/sub-agents), read 2026-11-17
- Frontmatter fields, `model` values, `isolation: worktree` (branches from the default branch, cannot be switched off per call), discovery locations, silent skipping of malformed files.
- Validated by: the static check of the ten role files (`docs/status.md`, role check). Real discovery in `claude` on Windows was not run (issue 1).

## Tauri 2 custom protocols (docs.rs `Builder::register_uri_scheme_protocol`), read by asset-architect 2026-11-17
- On Windows a scheme `x` is served at `http://x.localhost/<path>` (or `https://` with `use_https_scheme`); on Linux and macOS at `x://localhost/<path>`. `fetch` needs `Access-Control-Allow-Origin`.
- Validated by: the S3 emulation in headless Chrome (`spikes/s3-viewer/report.md`). Not validated in WebView2.

## three.js loaders (three 0.187.0 source), read during S2/S3
- GLTFLoader loads embedded GLB textures through `blob:` URLs (CSP `connect-src` needs `blob:`); FBXLoader keeps only the basename of absolute texture paths; OBJLoader does not load `.mtl` itself; FBX materials are one-sided Phong.
- Validated by: S3 runs and screenshots (`spikes/s3-viewer/shots/`).

## OKF KayKit repository (`okf-kaykit-assets`, Eric's own derived data), read-only
- v5 and v6.1 SHA-256 path indexes (git history), change-impact record, `logical-assets.ndjson`, `file-edges.ndjson`, `map_kaykit.py` grouping and edge-count rules (OKF counts embedded `data:` edges as resolved; repeated `map_*` keys per MTL block collapse in OKF).
- Validated by: S1 reconcile (38/38 checks) and the Phase 1 oracle (`docs/evidence/phase1/`).

## Kenney `assets.json` and the June `asset-index` inventory, read-only
- `assets.json` lists pack, group, folder and files, with no per-item category; the asset-index YAMLs give 243,885 paths and sizes across five collections.
- Validated by: S4 count check (5 packs, 0% difference) and S5 corpus extraction.

## Iconarium (`C:\Projects\20261006-svg`, Eric's own code), read-only
- Search grammar and ranking (`query.rs`, `ranking.rs`, `catalog.rs`), cursor `StaleCursor` shape, SQLite migrations pattern, MCP server patterns, `justfile`, toolchain pin, lessons.
- Validated by: S5 parity tests and the WP-17 port (`crates/asset-core/src/search/`).
