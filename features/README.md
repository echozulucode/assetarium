# Assetarium behaviour (Gherkin)

These feature files describe what Assetarium does for the people and agents who use it, in the team's own words: packs, the catalog, assets, handles, representations, companions, projects. They are the acceptance criteria behind `docs/plan.md` §8 and `docs/implementation-plan.md` (contract v5, §16–§19). Thresholds, sample sizes and limits are not in the scenarios; they live in `support/interaction_contract.yaml`, which step definitions read.

No step definitions exist yet. The existing Rust tests (`crates/*/tests/`) and the Phase 1 oracle already prove most `@phase-1` scenarios; wiring these files to an executable runner is planned with Phase 2 QA (see `docs/status.md`).

## Layout

| Folder | Features |
|---|---|
| `ingest/` | Adding a pack; pointing the catalog at a moved pack; pack licences |
| `catalog/` | Asset identity; asset details and file resolution; catalog health; managing packs |
| `search/` | Finding assets |
| `agents/` | An AI agent using the MCP server (Phase 2) |
| `projects/` | Importing assets into a Godot project and keeping it in sync (Phase 2) |
| `updates/` | Updating a pack to a new release (Phase 3) |
| `previews/` | Thumbnails, contact sheets, analysis (Phase 4) |
| `classification/` | Rules, review queue, audits, kits, the offline LLM batch (Phase 5) |
| `app/` | The desktop app (Phase 6): browsing, context menus, full-screen preview |
| `release/` | Versions, releases and updates of Assetarium itself (Phase 7 tooling, WP-78) |
| `security/` | Untrusted files and paths |

## Tag vocabulary

| Tag | Meaning |
|---|---|
| `@phase-1` … `@phase-7` | Phase that delivers the behaviour (plan §8) |
| `@wp-78` | Work package that delivers the behaviour (traceability to `docs/evidence/phase6/wp-78/brief.md`) |
| `@wip` | Not implemented yet; skipped by default |
| `@smoke` | Quick check on every change |
| `@real-data` | Needs the real asset collection on Eric's machine; not in `just ci` |
| `@windows` | Behaviour that only exists or can only be checked on Windows |
| `@security` | Guards against hostile files, path escapes or unsafe writes |

## Status

| Feature | Phase | State |
|---|---|---|
| `ingest/pack_ingest.feature` | 1 | Delivered; proven by WP-16/WP-18 tests and QA-1b |
| `ingest/pack_relocation.feature` | 1 | Delivered; another drive on Windows not yet checked |
| `catalog/asset_identity.feature` | 1, 3 | Delivered; update rules proven by the v5 → v6.1 replay (QA-3) |
| `catalog/asset_details_and_resolution.feature` | 1 | Delivered |
| `catalog/catalog_health.feature` | 1 | Delivered |
| `search/asset_search.feature` | 1 | Delivered |
| `security/untrusted_assets.feature` | 1 | Delivered (Windows-only rows pending) |
| `agents/mcp_asset_discovery.feature` | 2 | Delivered; QA-2, QA-2b |
| `projects/project_import_and_sync.feature` | 2 | Delivered; QA-2, QA-2b, WP-26 |
| `updates/pack_update.feature` | 3 | Delivered; QA-3, QA-3b |
| `previews/asset_previews.feature` | 4 | Delivered; QA-4 |
| `classification/asset_classification.feature` | 5 | Delivered; QA-5 (full-collection coverage pending, issue 25) |
| `catalog/pack_management.feature` | 6 | Delivered in the container (WP-78: Rust and vitest); Windows W13–W16 pending |
| `ingest/pack_licences.feature` | 6 | Delivered in the container (WP-78: Rust and vitest); Windows W13–W16 pending |
| `app/context_menus.feature` | 6 | Delivered in the container (WP-78: Rust and vitest); Windows W13–W16 pending |
| `app/full_screen_preview.feature` | 6 | Delivered in the container (WP-78: Rust and vitest); Windows W13–W16 pending |
| `release/app_release.feature` | 7 | Tooling delivered (WP-78); the first signed release, the dry run and the update path are Eric's W15 |
| `app/desktop_browsing.feature` | 6 | Delivered in the container through the dev bridge; Windows rows pending (checklist W1–W12) |
