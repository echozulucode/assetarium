# Phase 4 gate — QA-4 (qa-verifier) and FE-4 (fresh-eyes-reviewer)

**When:** WP-41…WP-44 merged; the lead gives the merge SHA. Exit evidence for plan §8 Phase 4: "48-cell sheet in under 2 s warm; pathological dataset passes without a crash".

## QA-4 (container)

1. `git rev-parse HEAD` = assignment SHA; `just ci-core` green (log kept).
2. `just datasets` then `assetarium-cli analyze` and `thumbs` over a temp pack made of `datasets/pathological/`: exit 0, every file has an envelope or placeholder, no panic in the log, peak RSS < 512 MB (`/usr/bin/time -v`).
3. Staged sample (`/mnt/user-data/uploads/game-assets`): temp catalog, `pack add` KayKit sample and Kenney sample, `analyze`, `thumbs`, `preview` of 48 ids twice: second run < 2 s (release build). Look at the sheet and describe it. MCP: Inspector-free rmcp client script calls `preview_assets` and reads one resource.
4. Try to break it: preview ids that are handles, old handles, tombstoned, from two packs; `--cell 9999`; a pack root renamed mid-run; `analyze` and `thumbs` concurrently; a glTF whose `.bin` is a symlink out of the pack (expect not read).

## QA-4 (VM; static Linux build as in QA-2/QA-3; every call ≤ 180 s, `--budget-secs 150`, demo catalog `$HOME/demo-v5`, never Eric's real catalog)

| Step | Expected |
|---|---|
| `pack add kaykit-adv --from "$HOME/mnt/game-assets/The Complete KayKit Collection v6.1/KayKit Adventurers 2.0" --version 2.0 --rules kaykit` | ok |
| `pack add kenney-nature --from "$HOME/mnt/game-assets/Kenney Game Assets All-in-1 3.5.0/3D assets/Nature Kit" --version 1` | ok |
| `analyze --budget-secs 150` repeated until exit 0 | each call < 180 s; `cached` grows; 0 panics |
| `search --rigged`, `search -k animation`, `show <Knight> --analysis` | characters rigged; Rig_Medium files `animation`; Knight and Rig_Medium share the rig signature |
| `thumbs --budget-secs 150` repeated; `preview` of 48 characters/props | warm sheet < 2 s; image looked at |
| `fbx_vs_sibling` example on KayKit Adventurers | numbers recorded for §19.2.7 |

## FE-4 focus

Hostile-file handling in `asset-analyze`/`asset-render` (sizes before allocation, recursion, fetch scope), the `fetch` closure in `analysis.rs`/`preview` (can anything outside the manifest be read?), cache poisoning (hash checked before writing a row?), stale render keys, MCP output sizes, any path from a file reaching a filesystem call.

Evidence: `docs/evidence/phase4/qa-4/`, `docs/evidence/phase4/fe-4.md`. Fixes in a WP-45 if needed; contract v5.1 records changes.
