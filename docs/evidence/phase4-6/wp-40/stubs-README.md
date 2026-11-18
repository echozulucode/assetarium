# WP-40 stubs (contract v5 freeze, part v5a)

Apply on `main` at `1cb46fa` (contract v4):

```sh
cp -r stubs/files/. <repo>/        # new and changed files, repository-relative
# or, for the 21 modified tracked files only:  git apply stubs/lead-owned.diff
```

`files/` holds every new or changed file (97). `lead-owned.diff` is the exact diff of the modified tracked files except
`Cargo.lock` (`files/Cargo.lock` is the resolved lock: +tauri 2.12.1 tree, gltf 1.4.1, image 0.25.10, webp 0.3.1,
symphonia 0.6.1, ttf-parser 0.25.1, ab_glyph 0.2.32, ureq 3.5.2, tiny_http 0.12.0).

Changed tracked files (all lead-owned or test asserts the change forces):

| File | Change |
|---|---|
| `Cargo.toml` | members `crates/assetarium-app`, `src-tauri` |
| `crates/asset-analyze/Cargo.toml`, `src/lib.rs` | deps; module list, `Fetch`, `analyzer_for`, versions |
| `crates/asset-render/Cargo.toml`, `src/lib.rs` | deps; module list, `RENDERER_VERSION`, `RenderError`, sizes |
| `crates/asset-catalog/Cargo.toml`, `src/lib.rs` | `ureq`, `base64`; modules `analysis`, `preview`, `classify`, `migrate`, `tagging` |
| `crates/asset-catalog/src/dto.rs`, `reader.rs` | `AssetDetail.analysis` (optional, skipped when absent); reader sets `None` |
| `crates/asset-core/src/lib.rs` | modules `facts`, `classify` |
| `crates/asset-core/src/index/schema.rs` | cache migration `0002_previews` |
| `crates/asset-core/src/search/catalog.rs` | appended v5 block: `RankedRows`, `FacetCounts`, four `todo!("WP-44")` methods |
| `crates/asset-core/tests/wp17_index.rs` | cache `user_version` = number of cache migrations |
| `crates/assetarium-cli/src/main.rs`, `commands/mod.rs` | 7 commands |
| `crates/assetarium-cli/src/mcp/mod.rs` | `preview_tools`, `tag_tools` routers; resources capability, `list_resource_templates`, `read_resource`; instructions lines 2–3 |
| `crates/assetarium-cli/tests/wp21_mcp.rs` | `preview_assets` in the read tools; `tag_assets` listed with `--allow-tagging` |
| `justfile` | `ci-core`, `ci-ui`, `dev`, `dev-ui`, `dev-ui-bridge`, `bridge`, `build`, `build-debug`, `deps`, `screenshots`, `datasets`, `bench-render`; `check`/`test` include the UI |
| `.gitignore` | `node_modules/`, `/dist/`, `/src-tauri/{gen,binaries,target}/`, `/datasets/pathological/` |
| `.claude/agents/ui-engineer.md` | owns `crates/assetarium-app/` too; note on the shell not compiling in the container (configuration: lead's decision) |

## Checks run at WP-40 (copy of `1cb46fa` + these files, in `/work/wp40-check`, since deleted)

| Command | Result |
|---|---|
| `RUSTUP_TOOLCHAIN=stable CARGO_TARGET_DIR=/work/target-wp40 cargo check --workspace --exclude assetarium --all-targets` | ok, no warnings |
| `cargo clippy --workspace --exclude assetarium --all-targets -- -D warnings` | ok |
| `cargo fmt --all -- --check` (whole workspace incl. `src-tauri`) | ok |
| `cargo test --workspace --exclude assetarium` | 341 passed, 0 failed (two Phase 2 asserts updated, see above) |
| `cargo tree -p assetarium` | resolves: tauri 2.12.1, tauri-plugin-dialog 2.8.1, tauri-plugin-opener 2.7.0, drag 2.1.1 |
| `npx -p typescript@5.9.3 tsc --noEmit --strict … src/api/types.ts src/api/backend.ts` | ok |

Not run: compiling `src-tauri` (needs WebKitGTK, not installed here; Eric's W1), `npm install`/`tsc -b` over the
whole UI (no `package-lock.json` yet: the lead runs `npm install` once at the freeze and commits the lock), anything on
Windows. `todo!()` bodies registered as MCP tools (`preview_assets`, `tag_assets` with the flag) would panic if called
before WP-43/WP-53 land; nothing in `ci-core` calls them.

Not in v5a (needs WP-31's paths, so after the Phase 3 merge — v5b): `RulePacks::embedded()` + `kenney`, `limezu`;
`grouping.format_dir_ids`; new `rules/kenney.yaml`, `rules/limezu.yaml` (WP-52 content).
