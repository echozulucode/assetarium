# Assetarium task runner (https://just.systems). Install: winget install Casey.Just (or cargo install just)
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]

# List available recipes
default:
    @just --list --unsorted

# The gate on Windows (Eric): formatting, lints, type check, all tests including the Tauri shell
ci: check test

# Formatting, TypeScript and clippy with warnings as errors
check: deps
    cargo fmt --all -- --check
    npx tsc -b
    cargo clippy --workspace --all-targets -- -D warnings

# All workspace tests (fixtures only; never the asset folders) and UI unit tests
test: deps
    cargo test --workspace
    npm test

# The Rust gate in the Linux build container (no WebKitGTK): everything except the Tauri shell
# crate `assetarium` (contract v5 §19.5.2)
ci-core:
    cargo fmt --all -- --check
    cargo clippy --workspace --exclude assetarium --all-targets -- -D warnings
    cargo test --workspace --exclude assetarium

# The UI gate (any machine with Node 22): type check and unit tests
ci-ui: deps
    npx tsc -b
    npm test

# Run the desktop app in dev mode on this machine's catalog (Vite hot reload + Rust backend).
# Builds the debug CLI first, so target/debug/assetarium-cli(.exe) sits beside the debug app
# (Settings > Command line & MCP shows it; WP-69)
dev: deps
    cargo build -p assetarium-cli
    npm run tauri dev

# UI only, in a browser, against the built-in mock backend (no Rust needed)
dev-ui: deps
    npm run dev:mock

# UI in a browser against a real catalog through the dev bridge (run `just bridge` first)
dev-ui-bridge: deps
    npm run dev:bridge

# Dev bridge: the app's commands over HTTP on 127.0.0.1:1430 (catalog from config.toml or --catalog)
bridge *ARGS:
    cargo run -q --release -p assetarium-app --bin assetarium-bridge -- {{ARGS}}

# The bundler signs the installer for the auto-updater, so `build` needs the private key. Checking
# first fails in a second instead of after a long compile that leaves an .exe without a .sig.

# Signed release installer (NSIS, bundles assetarium-cli) in target/release/bundle/nsis/ — needs TAURI_SIGNING_PRIVATE_KEY
build: deps
    @node tools/updater-key.mjs --check
    npm run tauri build -- --config src-tauri/tauri.bundle.conf.json

# Installer WITHOUT updater signing — local testing only, never for a release
build-unsigned: deps
    npm run tauri build -- --config src-tauri/tauri.bundle.conf.json --config src-tauri/tauri.unsigned.conf.json

# Bump the version in all three files that carry it, e.g. `just bump patch --tag` (never pushes)
bump *ARGS:
    node tools/bump-version.mjs {{ARGS}}

# Verify the three version files agree with a version or tag (what the release workflow checks)
check-version VERSION:
    node tools/bump-version.mjs --check {{VERSION}}

# One-time: generate the updater signing key in ~/.tauri and write its PUBLIC key into tauri.conf.json
updater-key:
    node tools/updater-key.mjs

# Debug build of the app without installers
build-debug: deps
    npm run tauri build -- --debug --no-bundle

# Install JavaScript dependencies when missing or when package.json / package-lock.json changed
deps:
    @node tools/ensure-deps.mjs

# Screenshots of the UI states (mock backend by default; BACKEND=bridge for a real catalog)
screenshots: deps
    npm run screenshots

# asset-core tests only
test-core:
    cargo test -p asset-core

# Format the workspace
fmt:
    cargo fmt --all

# Run the CLI, e.g. `just cli search banner`
cli *ARGS:
    cargo run -q -p assetarium-cli -- {{ARGS}}

# Install assetarium-cli on PATH
install-cli:
    cargo install --locked --path crates/assetarium-cli

# MCP Inspector against the stdio server (Phase 2)
mcp-inspect:
    npx --yes @modelcontextprotocol/inspector@2.10.1 cargo run -q -p assetarium-cli -- mcp

# Phase 1 acceptance against the real KayKit folder and the OKF repo (implementation-plan §5.6); not in ci
oracle-kaykit ROOT OKF *ARGS:
    cargo run -q --release -p asset-core --example oracle_kaykit -- "{{ROOT}}" "{{OKF}}" {{ARGS}}

# Generate the deterministic pathological dataset (hostile files for every analyzer; contract v5 §19.2.10)
datasets:
    cargo run -q --release -p asset-analyze --example gen_pathological -- datasets/pathological

# Render benchmark over a folder of models/images (p50/p95 per format; S2 parity)
bench-render DIR:
    cargo run -q --release -p asset-render --example bench_render -- "{{DIR}}"

# Phase 3 acceptance, core level (WP-31): v5 -> v6.1 replay from listings, no asset file read
# (implementation-plan §5.6, §18.10). DIR holds v5.okf.ndjson, v61.manifest.ndjson, refs.ndjson,
# subpacks.yaml. Exit 0 = every number matches, 1 = mismatch. Not in ci.
replay-s1-core DIR *ARGS:
    cargo run -q --release -p asset-core --example replay_s1 -- "{{DIR}}" {{ARGS}}

# Phase 3 acceptance, end to end (WP-32): pack add --from-manifest, pack update staging, apply,
# index, through the asset-catalog API in a temporary catalog. Same DIR, same numbers. Not in ci.
replay-s1 DIR *ARGS:
    cargo run -q --release -p asset-catalog --example replay_s1_e2e -- "{{DIR}}" {{ARGS}}
