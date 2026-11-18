# Schedule to the prototype (contract v5)

At most three engineers at a time (QA and fresh-eyes reviewers are not counted; they run on frozen SHAs). Every engineer works in its own worktree with its own `CARGO_TARGET_DIR`; disk: delete merged worktrees' targets (lesson 5) — five Rust targets at ~6 GB each do not fit, so at most three Rust targets exist at once.

## Order

| Wave | Starts when | Seat 1 | Seat 2 | Seat 3 | Gate / lead work |
|---|---|---|---|---|---|
| 0 | now | WP-31 (running) | WP-32 (running) | **WP-41** analyzers | Lead commits **v5a** (stubs; touches no WP-31/32 path) + `package-lock.json` + `public/icon.svg` |
| 1 | Phase 3 merged; QA-3/FE-3 run in parallel | **WP-42** renderer | **WP-44** facts + gallery rows (needs `asset-core` free of WP-31) | WP-41 (cont.) | Lead commits **v5b** (`rules.rs` embedding, `format_dir_ids`) |
| 2 | WP-41 and WP-42 merged (WP-43 can start on stubs at wave 1 end) | **WP-43** previews/analysis/MCP | **WP-61** app core + bridge + shell | **WP-62** React UI (mock first, bridge after WP-43/61) | **QA-4 / FE-4** as soon as WP-41…44 are merged (Phase 4 gate) |
| 3 | WP-44 merged (index/build.rs free) and WP-62's shell merged | **WP-51** classify core | **WP-52** rule packs (taxonomy-curator) | **WP-63** viewers | WP-70 icons/quick-start (lead) |
| 4 | WP-51 merged | **WP-53** classify/tag/audit/migrate | **WP-54** Haiku batch (offline) | **WP-64** app integration | **QA-5 / FE-5** (Phase 5 gate) |
| 5 | all merged | fixes from FE-5/FE-6 (WP-55/WP-65 if needed) | | | **QA-6 / FE-6**, then Eric's §19.8 checklist |

Critical path: Phase 3 merge → WP-44 → WP-43 → WP-61/WP-62 bridge integration → WP-64 → QA-6. Classification (wave 3–4) enriches the prototype (categories, facets, tags) but does not block `just dev` from being useful: if time runs out, Eric gets a prototype without Phase 5 labels, and the app shows Tier-0 kinds and facts.

Why this order:
- WP-41 is the only Phase 4 package that touches nothing Phase 3 owns, so it fills the free seat now.
- WP-44 and WP-51 both edit `index/build.rs`: serial, WP-44 first (facts are needed by classification and by the gallery).
- The UI (WP-62) starts against the mock and the frozen `types.ts` before any backend exists; WP-61's `dto_json_fixtures` test keeps the two in step.
- WP-63 waits for WP-62's first merge so both instances do not create the app shell twice.

## Acceptance items only Eric can check (Windows)

| # | Item | Why not here |
|---|---|---|
| W1 | `just ci` including the `assetarium` (Tauri) crate and libwebp-sys under MSVC | no WebKitGTK in the container; Windows toolchain |
| W2 | `just dev` opens on his real catalog | his machine, his catalog |
| W3 | 3D viewer in WebView2: rotate, FBX cape (DoubleSide), clip on the Knight, textured OBJ | S3 was emulated in Chrome/SwiftShader |
| W4 | `pack` protocol on WebView2 incl. an NTFS junction → 403 (app `/#/selftest`) | WebView2 + NTFS |
| W5 | Drag-out into Explorer and Godot | native OS drag |
| W6 | Copy path into Explorer; reveal | Explorer |
| W7 | Import from the app into a Godot project; `sync --check` | Godot on his machine |
| W8 | Audio playback via the protocol | WebView2 media pipeline |
| W9 | `just build` → NSIS installer → install → app + `assetarium-cli` on PATH | Windows bundler |
| W10 | Scroll performance on his catalog | real GPU/display |
| W11 | Long paths (> 260) through `pack` and drag-out | NTFS |
| W12 | Full-collection `pack add`/`analyze`/`thumbs` times natively (VM numbers are mount-bound) | native I/O |

Plus, from earlier phases and still open (status.md next_actions): role discovery in a real `claude` session; Godot `.import` sidecars; 8.3 names.

## What QA can check on the Linux VM (each call ≤ 180 s)

Static Linux builds as in QA-2/QA-3, a demo catalog `$HOME/demo-v5` (never Eric's real catalog), packs read in place under `$HOME/mnt/game-assets/...`: `pack add` of single sub-folders (KayKit Adventurers 2.0; Kenney Nature Kit; a LimeZu `ME_Theme_Sorter_16x16` subtree), then `analyze`/`thumbs`/`classify llm prepare` with `--budget-secs 150` repeated until exit 0, `preview` timing, `classify` coverage, `migrate asset-index` against the real `asset-index` folder, `assetarium-bridge` answering `curl`. No network calls, no `classify llm submit`.
