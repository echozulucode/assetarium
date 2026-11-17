# Assetarium task runner (https://just.systems). Install: winget install Casey.Just (or cargo install just)
set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"]

# List available recipes
default:
    @just --list --unsorted

# The gate: formatting, lints, tests
ci: check test

# Formatting and clippy with warnings as errors
check:
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings

# All workspace tests (fixtures only; never the asset folders)
test:
    cargo test --workspace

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

# Phase 3 acceptance: v5 -> v6.1 replay (implementation-plan §5.6); not in ci
replay-s1 OKF V61ROOT:
    @echo "replay-s1 arrives with WP-31/WP-32 (Phase 3)"
