# Assetarium behaviour (Gherkin)

These feature files describe what Assetarium does for the people and agents who use it, in the team's own words: packs, the catalog, assets, handles, representations, companions, projects. They are the acceptance criteria behind `docs/plan.md` §8 and `docs/implementation-plan.md` (contract v3, §17). Thresholds, sample sizes and limits are not in the scenarios; they live in `support/interaction_contract.yaml`, which step definitions read.

No step definitions exist yet. The existing Rust tests (`crates/*/tests/`) and the Phase 1 oracle already prove most `@phase-1` scenarios; wiring these files to an executable runner is planned with Phase 2 QA (see `docs/status.md`).

## Layout

| Folder | Features |
|---|---|
| `ingest/` | Adding a pack; pointing the catalog at a moved pack |
| `catalog/` | Asset identity; asset details and file resolution; catalog health |
| `search/` | Finding assets |
| `agents/` | An AI agent using the MCP server (Phase 2) |
| `projects/` | Importing assets into a Godot project and keeping it in sync (Phase 2) |
| `updates/` | Updating a pack to a new release (Phase 3) |
| `security/` | Untrusted files and paths |

## Tag vocabulary

| Tag | Meaning |
|---|---|
| `@phase-1`, `@phase-2`, `@phase-3` | Phase that delivers the behaviour (plan §8) |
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
| `catalog/asset_identity.feature` | 1, 3 | First-mint rules delivered; update rules are Phase 3 |
| `catalog/asset_details_and_resolution.feature` | 1 | Delivered |
| `catalog/catalog_health.feature` | 1 | Delivered |
| `search/asset_search.feature` | 1 | Delivered |
| `security/untrusted_assets.feature` | 1 | Delivered (Windows-only rows pending) |
| `agents/mcp_asset_discovery.feature` | 2 | In progress |
| `projects/project_import_and_sync.feature` | 2 | In progress |
| `updates/pack_update.feature` | 3 | Planned |
