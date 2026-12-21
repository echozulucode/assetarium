---
type: status
updated: 2026-12-21
current_phase: "6 — Windows W1 passed locally. W2 through W12 remain separate checks."
blockers:
  - "Interactive Windows checks and installer verification remain outside the local CI run."
  - "Role discovery not yet checked in a real `claude` session on Windows (issue 1)"
next_actions:
  - "WP-78 built on branch wp78 (contract §19.27, §19.27.8 as built; @wp-78 features). Eric: `just ci` (W1) on the branch, then W13-W17; review and merge. Release: docs/runbooks/release.md (W15)"
  - "Review the local branch and the remaining Windows checklist. Keep installers and release on hold."
  - "Eric: follow docs/runbooks/prototype.md to create the real catalog and add KayKit (v5 then 6.1.0), Kenney per top folder, LimeZu; then the Windows checklist"
  - "Eric: confirm the Haiku model ID and a spending cap before any `classify llm submit` (nothing has been submitted)"
---

# Status Log

Newest session first.

## WP-78: pack management, licences, menus, full-screen preview, release tooling (2026-12-21)

Eric's requests after the dependency update: review Iconarium's recent changes, our own right-click menus on items and packs, removing packs, a full-screen preview with deeper zoom, adding a pack without a version, licence detection that "does not detect at all", and Iconarium's version bump and release. Decisions D1–D4 and the own-pack ruling are in the brief; contract §19.27 (v5 amendment) and §19.27.8 (as built). Built by the lead in one session on branch `wp78` (no subagents), in the Linux container.

| Area | Delivered |
|---|---|
| Licences | Cause found: detection worked on the texts but nothing ever recorded it (the runbook adds packs without `--license`; the CLI only hinted). Now a clear licence is recorded at add and update and for existing packs (`pack license --detect-all`, Packs → Check licences, once per opened catalog in the app), marked `detected`; own packs (`own: true`) need none; walk depth 3, identical texts grouped, UTF-16 |
| Packs | `pack remove` (hide and forget the folder; nothing deleted; one short confirmation in the app), `pack add` of a removed pack re-adds it with its IDs, `pack edit` (`--own`); app Remove and Edit details dialogs |
| No version | `--version` optional on `pack add/update --from`; key `0+YYYYMMDD[.N]`, shown as "no version" |
| Menus | Global rule (no WebView menu), text menu, pack/folder/asset menus on every surface, Shift+F10 |
| Preview | Full-window overlay (Shift+Enter, Maximize, menu): ←/→, F11, 2D colour copy and flip/rotate, 3D presets, plain shading, background, snapshot; deferred items in issue 37 |
| MCP | One-or-many list parameters, numbers as references (Iconarium `048575e`); removed-pack wording |
| Release | `just bump`, `just check-version`, `just updater-key`, signed `just build` / `build-unsigned`, updater + process plugins on the 2.14 / 2.4 lines, CI/release/dry-run workflows, update UI, `docs/runbooks/release.md` |

**Gates in the container:** `cargo fmt --check`; `cargo clippy --workspace --exclude assetarium --all-targets -D warnings`; all Rust tests except the Tauri crate; `tsc -b`; vitest 338 tests in 29 files. New tests: `asset-catalog/tests/wp78_packs.rs`, `assetarium-cli/tests/wp78_cli.rs`, `mcp/lenient.rs`, `src/app/wp78.test.tsx`; tests that encoded the replaced rules were updated (wp71 licence table and CLI, wp32 usage list, wp65 capability list, wp69 version rule, wp73 badge selector). **Not run:** `just ci` on Windows (W1), the Tauri shell's tests on Windows, the real catalog, QA-12 and FE-9.

## Windows W1 and dependency maintenance (2026-12-21)

Final W1 totals from `just ci` were 910 Rust passes with eight ignored and 315 UI passes in 27 files with no skips. Six React act warnings remain. The frontend production build passed with a chunk-size warning. The JSON fixture tests now run in Node and require the checked-in inputs. Rust and TypeScript verify the same binary search fixture.

The local branch `codex/assetarium-advisory-refresh` passed the Windows `just ci` gate on MSVC with Rust 1.97.0. The dependency update cleared nine RustSec advisory matches on the December 19 snapshot. Six maintenance notices and one glib soundness notice remain. No installer, signing, publication or remote assessment was performed.

CLI and MCP fixtures now use disposable data on Windows. The tests exercise Windows path display, Unicode key collisions, file-backed preferences and the actual temporary log location. A process-wide test hook coordinates competing readers. FE-8 measures CPU time and peak working set on Windows. The SWF renderer can reuse a composited row on full-frame solid backgrounds with identical rows. Pixel comparisons and the original timing checks passed.

## WP-75 to WP-77: QA fixes, more formats, hardening (2026-11-20 to 21)

| WP | Delivered | Gate |
|---|---|---|
| 75 | QA-8 fixes: 8.3 folder map per manifest; FK child indexes (pack replace 37 s → 2 s at 300k files); CC0 negation guard | QA-9 pass (issue 32 widened) |
| 76 | Eric's requests: txt hidden by default; FBX thumbnails (binary/ASCII, transforms, textures); .blend embedded previews (plain/gzip/zstd, old and new headers). Gaps: SWF frame scrubber (frames via `thumb ?f=`), capped LZMA SWF, isometric/staggered/hex TMX, binary DXF, OBJ 8.3 textures in the 3D viewer. QA follow-ups: analysis claims (issue 34), CC0 guard v2 (issue 33), get_cards pending memo | QA-10: functional pass; FE-8 and QA-10 hostile-cost findings → WP-77 |
| 77 | Fill, transform and texture budgets in every mesh render; FBX cap 1M triangles; ZWS cap 32 MiB; TMX early refusal; SWF decode cache and frame lane; CC0 commercial guard and linear scan; claims races; lock release | QA-11 pass at 687db67: 921 Rust / 274 UI tests, replays 35/35 and 55/55, every hostile recipe < 2 s and < 512 MB, normal renders pixel-identical to f429b17 |

Contracts §19.25.9, §19.26, §19.26.14-15. Issues 32-35 open (accepted for the prototype). Lesson 25 (no shared target dir across worktrees).

## WP-71 and WP-72: fixes and formats from Eric's first trial (2026-11-20)

Eric's first Windows run (KayKit in the GUI, MCP in an agent) found: thumbnail jobs slowing from 2,568 to ~70 a minute; `Mannequin_Medium` reported as a different rig from the `Rig_Medium` animations; no licence recorded; no hint that `import_assets` needs `--allow-import`. He also asked for SVG, SWF, STL, MAT, 3DS, TMX and DXF previews, `url`/`xml` hidden by default, and formats in A-Z order. Contracts §19.24 and §19.25 (v5 amendments); evidence in `docs/evidence/phase6/wp-71-72/`.

| WP | Delivered |
|---|---|
| 71C core | Jobs plan once and resume at a cursor (a debug-build 5,000-asset job keeps 6-12k assets/min in every window); dev builds optimize asset-render, -analyze and -catalog; rig relation exact/compatible/incompatible with missing joints (Medium vs `Rig_Medium`: compatible, missing `handslot.l/r`); licence detection in preflights; `set_license` |
| 71S CLI/MCP | `pack license`, licence hints, `--license-file`; MCP instructions built from the flags (say how to enable import and tagging); `license: not recorded`; rig line and `find_related` mode `rig` |
| 71U UI | Rig block, rig related mode, compatible clip labels, licence pre-fill with "detected from … — check", Packs → Edit… |
| 72A analyzers | SVG (resvg 0.48.1), SWF frame 1, STL, 3DS, DXF, Tiled TMX/TSX, Unity MAT: facts, thumbnails, 57 hostile files. Real Kenney Jumper SVG/SWF and a Mini Car Kit `.mat` render correctly |
| 72C core | Index-only media/kind table (no ID, manifest or grouping change; replays unchanged), hidden formats (`url`, `xml`), A-Z formats, 1024/2048 views, pack-only dependency resolution |
| 72S, 72U | MCP hidden-format option and taxonomy formats; STL/3DS 3D viewer, raster viewer, MAT table, hidden-formats dialog |

Decisions 22-24 in `plan.md`; issues 30-31; lesson 24.

## Phases 3-6: the prototype (2026-11-18, overnight)

Eric asked (17 Nov, 22:41) to keep working through the phases while he was away so he can try a fully featured prototype. Phase gates ran as internal QA and fresh-eyes reviews. `main` at the latest docs commit; fast-forwarded to your repo through git bundles; nothing pushed.

| Phase | Delivered | Gate evidence |
|---|---|---|
| 3 Pack update | `pack update` (stage, `--apply`, tombstone gate, `--relink`), `pack diff`, `pack regroup`, `projects`, `pack add --from-manifest`, resumable hashing (`--budget-secs`, exit 6, `--no-cache`) | Both v5 → v6.1 replays reproduce S1 exactly; the real folders on the VM give the same numbers (QA-3). FE-3 (1 High) and QA-3/3b defects fixed (WP-33, WP-34) |
| 4 Analyzers and previews | glTF/GLB, OBJ/MTL, FBX (binary and ASCII), images, sheets, atlases, audio, fonts; rig signatures and clips; CPU thumbnails (WebP), waveforms, font samples; 48-cell contact sheets; `analyze`, `thumbs`, `preview`; MCP `preview_assets` and thumbnail resources | 48-cell sheet 0.11-0.18 s warm, 0.95 s cold (bar 2 s); pathological dataset without a panic (QA-4). FE-4 (2 High: hostile font abort, transient failures remembered) fixed in WP-45 |
| 5 Classification | Rules engine (port of S4), rule packs for KayKit, Kenney, LimeZu; tag files, `tags.yaml` overlay, effective labels; `classify`, review queue, audits; `tag` and MCP `tag_assets`; `migrate asset-index`; Haiku batch classifier built and tested offline only | Coverage on subsets: LimeZu 70.9 % (Python 71.4 %), KayKit 6 sub-packs 90.9 %, Kenney 2 kits 74.6 %; audits 17/20 on two samples; `migrate` on the real asset-index: 7 kits, 0 unmatched, source untouched (QA-5). Full collections on Windows (issue 25). FE-5 (1 High: API key would follow redirects) fixed in WP-55 |
| 6 Desktop app | `assetarium-app` core (no Tauri dependency), dev bridge, Tauri shell from Iconarium, React UI (gallery, search, facets, folder tree, detail panel, multi-select), viewers (three.js 3D with rig clips, image with pixel grid, sheet slicer, audio, font), tag editor, import dialog, jobs, related lists, self-test page, icons, quick-start and runbooks | QA-6 through the bridge: self-test 12/12, 33/33 protocol probes, CORS and write gating, import through the app. FE-6 (1 High: grid blinked during long jobs) fixed in WP-65; QA-6 defects fixed in WP-66 (folder tree; a 40 ms Nagle stall on every bridge call; names capped). Search to first cards at 250k: p95 133-176 ms on 2 vCPUs with software rendering (bar 150 ms; native re-measure W10) |

**Tests:** `just ci-core` 660 Rust tests and `just ci-ui` 140 UI tests on merged main after WP-67.

**Afternoon (18 Nov, while Eric was away):** cleanup of scratch files (repo `.transfer`, the VM home, the container); WP-56 closed issues 21 and 26 and tuned the rules for the audit errors; WP-67 closed issue 27 (folder and taxonomy listings cached per generation and warmed in the background: 0.15–0.20 ms warm at 250k assets).

**Choices made under ambiguity (all recorded in plan §10, contract §18-§19 and issues):** the UI gate runs on mock data plus the dev bridge, since the Tauri crate cannot compile without WebKitGTK; the Haiku batch is never submitted (cost); Kenney is added per top folder because its rule pack matches sub-pack names; KayKit's `neutral` colour folder maps to `grey`; the "v5" KayKit folder on your drive holds v6.1 content, so v5 comes from the OKF listing (issue 22); the 250k search bar is measured again natively (W10).

**Process notes:** two merge-only compile breaks (lessons 15, 20) were caught by running the full gate after each merge; container disk ran out twice until the dev profile switched to line tables only (lesson 21); every server restart resumed the running agents from their transcripts.

## Session: 2026-11-17 (late night) — Eric away; working toward a full prototype

**Eric (22:41):** keep working through the next phases; he wants to try a fully featured prototype when he is back (plan decision 21).

**Actions:** WP-40 (architect) drafts contract v5 for Phases 4–6 plus the Phase 7 minimum to run the prototype on Windows, with stubs and work packages for up to three parallel engineers. Iconarium `0f051f3` cloned into the container from a bundle (read-only reference; Eric's uncommitted change in its `mcp.rs` was not touched). The retiring `asset-index` `curated/` and `annotations/` (two small YAML files) staged for the kit migration. Disk: cleared the lead's own build caches (container disk had reached 2 GB free).

**Progress:**
- WP-31 merged (`c5f1495`): `just replay-s1-core` reproduces every §18.10 number. WP-32 merged after rebasing on it: `just replay-s1` end to end (pack add from the v5 listing, stage, apply, diff) exact; 412 tests at `8ef6951`.
- FE-3 (Phase 3 review): no Critical; 1 High (a resumed hash run trusted a stale saved walk), 3 Medium, 6 Low. Fixes in WP-33 (`docs/evidence/phase3/fe-3-review.md`). QA-3 is running at `8ef6951` and will be re-run after WP-33.
- Contract v5 frozen (`7b73e7c`, §19): analyzers, thumbnails and contact sheets, `preview_assets`, classification (rules, tags, audits, kits migration, Haiku batch offline), the desktop app (new `assetarium-app` crate with no Tauri dependency, dev bridge, thin Tauri shell copied from Iconarium, React UI with a mock mode). Work packages and the schedule in `docs/evidence/phase4-6/wp-40/`. Container gate is `just ci-core` plus `just ci-ui`; full `just ci` (with the Tauri crate) is Eric's Windows check W1.
- QA-3 (`8ef6951`): the production route on the VM with real KayKit folders (OKF listing with references borrowed from v6.1, then `pack update` from the v6.1 folder, two resume rounds each) gives the §18.10 numbers exactly; gate, tampering, revival and impact checks pass; defects D1–D8 fixed in WP-33, D9 is issue 22 (the "v5" folder on Eric's drive holds v6.1 content). Evidence `docs/evidence/phase3/qa-3/`.
- Merged: WP-33 (FE-3 and QA-3 fixes, contract §18.12), WP-41 (analyzers), WP-44 (facts in the index, gallery rows, facet counts), WP-42 (renderer: model thumbnails p95 about 19 ms at 256 px, 48-cell sheet about 90 ms), WP-70 icons. 472 tests in `just ci-core`.
- QA-3b (`89dd951`): replays exact, most fixes verified; D10 (issue 23: resumed hashing re-stats the saved walk outside the deadline, so the real v6.1 update could not finish in 180 s calls on the slow VM mount) goes to WP-34; D11 accepted by design (stat-keyed cache; `--no-cache` added in WP-34).
- Phase 4 merged: WP-43 (analysis run, previews, `preview_assets`), WP-45 (FE-4 fixes: hostile font abort, transient companion failures, fetch memo and caps, memory gate, marker). QA-4 passed every gate step at `80ac981` (48-cell sheet 0.95 s cold, 0.11–0.18 s warm; pathological dataset without a panic). FE-4: 0 Critical, 2 High, 5 Medium, 6 Low, all fixed in WP-45 (contract §19.15).
- Phase 5 and 6 merged so far: WP-51 (classification engine, tag files, overlays, effective labels), WP-52 (rule packs: KayKit 82.4 %, Kenney 48.0 %, LimeZu singles 71.4 % classified at T 0.7, measured with S4's Python), WP-61 (app core, dev bridge, Tauri shell; 546 tests), WP-62 (React UI), WP-63 (viewers). Contract v5.1 (§19.14): pack protocol serves audio, fonts and more image types.
- `just ci-core` at `2376d6e`: 587 tests.
- Running now: WP-53 (`classify`, audits, `tag`, `migrate asset-index`, MCP `tag_assets`), WP-54 (Haiku batch classifier, offline only), WP-34 (issue 23 and QA-4 low findings).

**Choices made under ambiguity:**
- The ui-engineer role file was not edited to add `crates/assetarium-app/`; ownership is recorded in contract §19 and passed to each worker, since roles are emulated here.
- WP-40's open questions take their defaults until Eric answers (`docs/evidence/phase4-6/wp-40/open-questions.md`): Haiku model `claude-haiku-5-5`, nothing submitted; pack slugs proposed but nothing added to his real catalog; FBX grouping switch and sheet regions deferred; `asset-index` migrated on a demo catalog only; unsigned installer without updater.
- Phase gates continue as internal QA and fresh-eyes gates and no longer stop for Eric.
- The Haiku batch classifier is built and tested offline; submitting it costs money, so it waits for Eric.
- Windows-only checks (Tauri build, NSIS installer) cannot run here; they go on Eric's checklist with mock-mode screenshots as evidence meanwhile.

## Session: 2026-11-17 (night) — Phase 3 approved

**Eric (21:42, 21:53):** approved Phase 3; MIT license; issue 18 option C on the condition that pack files are never moved or deleted (they are not: Assetarium only reads pack folders, invariant I5, and `--allow-import` inside a pack is refused); issue 20 option C.

**Actions:** `LICENSE` (MIT, byte-identical to Iconarium's) and `license = "MIT"` in the workspace; plan decisions 13 and 16–18. Replay inputs for `just replay-s1` (S1's v5 OKF path index, the v6.1 hash manifest, Phase 1's v6.1 references; paths, sizes and hashes only) copied from your repo's ignored spike output to the container at `/work/replay-data/`, not committed. WP-30 (architect): freeze the Phase 3 interface so WP-31 and WP-32 can run in parallel.

**WP-26 merged** (`0641dad`, 341 tests): re-importing an asset with a new `dest` removes its old unedited copies in the project; `sync --check` asks git (`notIgnored`, `tracked`) when git is present; QA-2b N2–N5 fixed. Issues 18 and 20 closed; issue 21 (`--allow-import` on an ancestor of pack roots) open. Contract §17.1.

**WP-30 frozen** (`efe5747`, contract v4 = §18): stubs for reconcile, sub-pack identity, update staging/apply/report/impact and the four commands; resumable hashing (hash cache, `--budget-secs`, exit 6); references for a release added from a listing are borrowed from identical bytes; `--apply` recomputes inputs and the tombstone gate. Exact asset-level replay numbers: v5 5,512 assets, v6.1 5,666; unchanged 4,854, moved 638, changed 6, new 168, tombstoned 14, revived 0; 0 model assets tombstoned. Work packages in `docs/evidence/phase3/wp-30/`. WP-31 (Opus) and WP-32 started in parallel.

**Choices made under ambiguity:**
- The hash-only replay runs in the container rather than on the VM, where one shell call is capped at 180 s.
- Lead rulings on WP-30: the replay's asset-level numbers are hard acceptance; exit code 6 = "incomplete, run again"; missing references refuse unless `--allow-missing-refs`; sub-pack identity runs the content round before the structure round.
- Eric (22:30) settled the two open questions: revival as proposed (plan decision 20); KayKit enters his real catalog at v5 first, then `pack update` to 6.1.0, after the Phase 3 gate (decision 19).

## Phase 2 done: MCP and project import (2026-11-17, late evening)

`main` at the docs commit after `a9c7989`, fast-forwarded to your repo through a git bundle; nothing pushed. Eric is away; this is the gate where the session stops.

**Delivered:** WP-23 core read API (lists, related); WP-22 project import and sync (`init`, `import`, `sync`, `sync --check`, `assets.toml`, `assets.lock`, the managed `.gitignore` block, Godot 4 conventions, `datasets/godot-demo/`); WP-21 MCP server (eight read tools over rmcp stdio, list commands, logging; issues 10-12 and 14 closed); WP-24 `import_assets` behind `--allow-import`; WP-25 fixes for the FE-2 review and QA-2 defects.

**Exit evidence (plan §8 Phase 2):**

| Criterion | Result | Evidence |
|---|---|---|
| An agent in a Godot test project finds and imports ten assets | A JSON-RPC client acting as the agent searched, inspected and imported ten real KayKit assets (door, torch, table, chair, barrel, chest, banner, bookcase, rug, wall) into the demo: 22 files, all byte-identical to the packs | `docs/evidence/phase2/qa-2/report.md` |
| No absolute path committed | None in `assets.toml`, `assets.lock` or `.gitignore` | QA-2 check 4 |
| No asset binary committed | `git check-ignore` matched every copied file; after WP-25 also after removing, moving and renaming (QA-2b check 3) | `qa-2/`, `qa-2b/report.md` |
| A fresh clone restores the files | `sync` wrote the same 22 files; `sync --check` works with no catalog and no packs | QA-2 check 5, QA-2b check 2 |
| `just ci` | 325 tests, fmt and clippy clean at `a9c7989` | `qa-2b/just-ci.log` |

**Review:** FE-2 found 1 Critical, 2 High, 5 Medium and 6 Low problems, almost all in project sync. The Critical one (files left on disk dropped out of the ignore block, so a commercial binary could be committed) was also found independently by QA-2 as D1. WP-25 fixed all of them except M5 (Godot behaviour, issue 17) and the Windows-only test of M1 (issue 19). QA-2b re-verified at `a9c7989`: 10 of 10 checks pass, five low or cosmetic findings left for a small WP at the start of Phase 3 (issues 18, 20). Contract v3 (`docs/implementation-plan.md` §17) records every behaviour change.

**Choices made under ambiguity:**
- `tag_assets` is listed for Phase 2 in contract §10, but it needs the overlay-tag writer, which is Phase 5, and plan §8 does not list it for Phase 2. I moved it to Phase 5 (contract v3).
- After `import --dest` moves an asset, the old unedited copy stays on disk, ignored, because import never deletes (FE-2 M4). This is safe but leaves clutter; a fix needs your call (issue 18).
- The log file goes to the platform data folder, as Iconarium does (QA-2 D3).
- A project synced before WP-25 gets two new lines in its block on the next `sync`; until then `sync --check` reports the block as out of date. Nothing is released, so there is no migration step.
- Low findings went to Phase 3 rather than another fix round now, since none affects the exit criteria.

**Screenshots:** `p2-mcp.png` (an agent finds, inspects and imports an asset over MCP; tool annotations) and `p2-sync.png` (a fresh clone restores ten assets; git sees no asset file), taken with the `a9c7989` build on the VM.

**Not run (Windows or later phases):** Godot editor import and `.import` sidecars; Windows paths, 8.3 names, junctions; `commit_assets = true`; concurrent MCP calls; pack-side control-file names (no fixture pack).

**Process notes:** WP-21 edited a lead-owned `Cargo.toml` to turn on a feature; accepted as its own commit, and the role rule stands. WP-21 and WP-22 merged without textual conflicts but did not compile together; fixed at merge (lesson 15). The harness refused QA-2's write of its own report; the lead wrote it from the hand-back.

**Proposed next (needs Eric):** Phase 3, pack update, as in contracts §13: WP-31 (`ledger/reconcile`, `subpack`) and WP-32 (`update/*`, `pack update`, `pack diff`, `pack regroup`, `projects`), then QA-3 replaying KayKit v5 → v6.1 against S1's numbers, and FE-3. A small surface WP for issues 18 and 20 runs alongside WP-31.

## Session: 2026-11-17 (evening) — Eric away for a day; Phase 2 started

**Phase:** 2 — MCP and project import (Phase 1 complete).
**Instruction from Eric (18:42):** send screenshots; update status, lessons, plan and issues; write Gherkin feature files; plan the next work package, assign it to the team and begin.

**Actions taken:**
- **Screenshots:** a fresh demo catalog on the VM (`$HOME/demo`, outside the repo and the asset folders): real `pack add` of KayKit Dungeon Pack 1.1 (1,754 files, 328 assets, 18.0 s). Captured `packs`, `search`, `search --files`, `doctor`, `show`, `resolve` and the catalog files, rendered as terminal screenshots and sent with the S2 thumbnail sheet and the S3 Knight.
- **Project docs** (project-docs conventions):
  - `plan.md` gains phase frontmatter (Phase 2 in progress), decisions 10–14 and an errors-encountered table.
  - New `research.md` holds the untrusted-source summaries.
  - Issue 8 is resolved by WP-18c; every resolved issue now has an attempt and a lesson.
  - Lessons 8–14 appended; `index.yaml` lists research, evidence and features.

**Choices made under ambiguity:**
- "Screenshots" was read as real CLI output on Eric's KayKit files plus the Phase 0 visuals, since there is no UI yet.
- "The next work package" was read as Phase 2 as planned in contracts §13 (WP-21, WP-22, WP-23, then QA-2 and FE-2).
- Phase 2 stops at its own QA and review gate for Eric, as Phase 1 did.

**Blockers:** none. Windows-only checks remain open for Eric (see next_actions).

## Phase 1 done: core and CLI (2026-11-17)

`main` at `c1585ee`, plus this docs commit. Your repo was fast-forwarded through git bundles; nothing pushed.

**Delivered:** WP-00 scaffold; WP-11 types, `RelPath`, IDs; WP-12 scan, manifests, lock, YAML/TOML; WP-13 rules, references, grouping, oracle; WP-14 ledger, guard, first mint, commit point; WP-15 roots, resolve, `pack` protocol handler; WP-17 SQLite index, sync, in-memory search; WP-16 catalog read side and the Phase 1 CLI (`doctor`, `pack add`, `pack locate`, `packs`, `scan`, `search`, `show`, `resolve`). Follow-ups: WP-13b, WP-17i, WP-18c/s/w.

**Exit evidence (plan §8 Phase 1):**

| Criterion | Result | Evidence |
|---|---|---|
| Reproduces OKF's 4,778 logical assets and 18,219 companion links on KayKit | match: 4,778 model assets with identical keys and formats; 18,219 references (4,324 / 4,437 / 4,659 / 4,799), 0 unresolved | `docs/evidence/phase1/qa-1b/oracle-report.json` (also at `8852778` and `34bbfed`) |
| `resolve` still works after the pack folder moves | `pack locate` to the second copy of the Dungeon pack verifies 64 sampled files; `resolve` returns paths under the new root with exists:true. On another drive: not run (Eric, Windows) | `qa-1b/report.md` |
| `just ci` | 238 tests, fmt and clippy clean | `qa-1b/ci.tail.log` |

**Real data:** `pack add` of KayKit Dungeon Pack 1.1 (1,754 files) gives 328 assets in 18.6 s through the VM mount. `search` takes 0.035 s on a 3,000-file fixture (debug build). At 250k synthetic files, p95 is 1.4–38.7 ms across all query classes, and cold open is 0.83–1.06 s against a 1 s bar (issue 13).

**Review:** FE-1 found 1 High, 6 Medium and 9 Low problems; all are fixed and recorded in contract v2 (`docs/implementation-plan.md` §16). QA-1b re-verified after the fixes.

**Not run (Windows-only or later phases):** native Windows build and `just ci`; long paths, junctions, rename retry, OneDrive placeholders; `pack add` of the whole KayKit collection (it exceeds the VM's 180 s call limit; run natively); cold-open re-measure (issue 13).

**Choices made under ambiguity:** repository license still open (`publish = false`); the sibling cap's side effect on KayKit textures (issue 15); index refs cache in `cache.sqlite3` with self-healing from roots (contract v2 §6).

**How this session built:** a cloud container clone with one git worktree per work package, merged by the lead and fast-forwarded to your repo through git bundles. The real-data runs used static Linux builds on your machine's VM.

## WP-00 scaffold (2026-11-17)

Eric approved contracts v1 and the plan §9 wording.

**Built:** a Cargo workspace with five crates (`asset-core`, `asset-analyze`, `asset-render`, `asset-catalog`, `assetarium-cli`).
- `rust-toolchain.toml` pins 1.97.0 (copied from Iconarium); `justfile` per contracts §2.3.
- Every module from the §13 list exists as a compiling stub.
- Shared types (§3), errors, search request types (§7) and `paths` signatures (§8) are written out, so parallel workers code against the same signatures.
- The CLI declares every command from §9. Each command file owns its own clap `Args`, so engineers never edit the lead-owned `main.rs`; an unimplemented command exits 1 and names its WP.
- `just ci` is green in the container (rustc 1.97.0). On Windows, `just ci` has not been run yet.

**Choices made under ambiguity:**
- Repository license (open question 16) was not picked. The workspace sets `publish = false` and no license field, which changes nothing until Eric chooses.
- The Phase 1 oracle is an `asset-core` example (`examples/oracle_kaykit.rs`, owned by WP-13), not a hidden CLI command.

**How work moves between machines:**
- This session builds in a cloud container: a clone of the repo, with engineers in `git worktree`s.
- Commits come back to `C:\Projects\assetarium` as git bundles, under the locally excluded `.transfer/` folder, fast-forwarding `main`. Nothing is pushed.
- Real-asset acceptance (the oracle) runs on Eric's machine through the VM shell, reading the asset folders read-only.

## Contracts v1 frozen (2026-11-17)

`docs/implementation-plan.md`, 796 lines, `contract_version: 1`. Drafted by `asset-architect` (Opus 5.5). Reviewed by `fresh-eyes-reviewer` (Opus 5.5, no build context), which found 9 High, 14 Medium and 10 Low problems. I accepted all of them, the architect revised, and §15 maps each finding to its fix. I spot-checked the High fixes in the frozen text.

The High findings, all fixed:
- A sub-pack re-exported with new bytes would lose every ID; fixed with a structure signal plus a blocking tombstone gate.
- Handles could be reissued and retarget a project; handles are now reserved forever.
- An ambiguous matching order could reintroduce the S1 byte-copy bug; it is now four full passes, with a fixture.
- Catalog writes were not crash- or concurrency-safe; fixed with the ledger as commit point and a catalog lock.
- `--apply` did not write what was reviewed; it now writes the staged ledger bytes exactly.
- `sync --check` could not pass in CI.
- gitignore metacharacters in real pack folder names (`fantasy_ [version 2.0]`) would let commercial files be committed.
- Index rebuild races and stale cursors; fixed with `BEGIN IMMEDIATE`, a signature check and a cursor epoch.
- `_root` handles were invalid.

**Plan text aligned:**
- §8 Phase 3 exit uses the exact S1 numbers. This was my decision, recorded as open question 1 in the contracts.
- §9's `import_assets` rule is reworded to match D9: a destination in a repo is allowed when the managed gitignore block is written. The literal old wording would have blocked D9's main case. Eric to confirm (contracts open question 18).

**Needs Eric before WP-00:** approve the contracts; the repository license (open question 16); confirm the §9 wording.

## Session: 2026-11-17 (afternoon): Phase 0 amendments approved; contracts step

Eric approved the Phase 0 proposals. Applied to `docs/plan.md`: §3 (claimed-once matching, sub-pack identity), §4 (per-pack SHA-256), §5 (Kenney tier 1, rule precedence, provisional role labels, per-pack tier-3 budget), §6 (CPU thumbnail renderer, `pack` protocol, CSP, FBX DoubleSide, rig signature), §7 (in-memory search with glob prefilter, NFC, asset-level default), §8 (Phase 0 done; contracts step 0b), §9 (Windows scan cost, unverified Windows items), §10 (decisions 6 to 9).

**Choices made under ambiguity:** "I agree with your proposals" also answered the three open questions, and I took my recommended option for each: MCP search returns logical assets by default (`--files` in the CLI); SHA-256 is opt-in per pack (on for KayKit); the contracts get a fresh-eyes review before Eric reviews them. All three are recorded as decisions 7 to 9 and are easy to reverse before Phase 1.

## Spike S5: scan and search at 250,000 files (2026-11-17)

Measured in the cloud container on local disk with a warm cache (the page cache cannot be dropped there). Corpus: the 243,885 real paths and sizes from `asset-index` (each collection matches its count) plus 6,115 synthetic, 250,000 in all; 167,572 logical units. The path list stays out of git.

**Number:**
- **Scan:** walk + stat of a 250k-file tree takes 0.49 s. A rescan detects exactly 0 changes, or exactly 2,500 for a 1% change, in 0.67 s. Manifest 38.7 MB in 88 ms. SQLite insert 0.78 s (59 MB).
- **Hashing:** BLAKE3 on the real size distribution, in RAM, at 5.4 GB/s on 1 thread.
- **Search, in-memory catalog (A):** Iconarium's `query.rs`/`ranking.rs` ported. Cold open (new process to first page) 408 ms; 151 MB RSS; built in 0.3 s. p95 is 7 to 12 ms for word, phrase, exclusion and Unicode queries, 21 ms for name globs, 40 ms for `re:` and 66 ms for path globs.
- **Search, A plus glob prefilter (`a2`):** path globs fall to 22 ms p95, with identical results.
- **Search, SQLite FTS5 (B):** fast on plain words (under 1 ms) but slow on everything A treats as substring: `re:`, Unicode and short terms all exceed 250 ms p95. The word tokenizer (B1) also misses substring hits that A finds, for example `ump` finds 940 in A and 0 in B1.

**Decision:** in-memory catalog primary (WP rule 1), with the glob literal prefilter; no FTS5 table. SQLite stays the store and the rebuildable index, as in Iconarium. The query must be NFC-normalized; an NFD query finds nothing in any engine.

**Projection for Windows** (assumed, not measured): the first scan is dominated by the cost of opening each file. At 0.3 ms per open (Defender-like), it takes about 80 s serial and about 16 s with 8 threads; at 1 ms, 4 minutes serial. So the scanner opens files in parallel, and rescans stay stat-only (about 1 s).

**Lead rerun:** query digests for A and a2, 45 queries, files level: 90 of 90 identical to the engineer's run.

**Not run:** Windows/NTFS walk (`s5-bench walk <root>` is ready for Eric), true cold cache, real disk reads, the 500k variant, multithreaded search.

## Spike S4: rule coverage (2026-11-17)

Rules only, no model or API calls. Units: KayKit = OKF logical assets (4,778); Kenney = kit items (45,883, from the `asset-index` inventory, count-checked against 5 packs with 0% difference); LimeZu = `modernexteriors-win` singles (3,490) plus 421 sheets reported separately. Draft taxonomy: 10 kinds, 33 categories (the WP text says 32, a miscount; its list has 33) (`spikes/s4-rules/taxonomy.draft.yaml`).

**Number** (after one rule-promotion round; precision on a held-out sample of 50 per pack, marked by me by name):

| pack | classified at T = 0.7 | residual | holdout precision | residual families → sheets of 24 |
|---|---|---|---|---|
| KayKit | 82.4% | 17.6% | 98% | 372 → 16 |
| Kenney | 46.2% | 53.8% | 88% | 3,081 → 129 |
| LimeZu singles | 70.2% | 29.8% | 96% | 118 → 5 (+ 421 sheets, ≤ 355,328 regions, not attempted) |

The kind check against OKF matched 4,777 of 4,778 KayKit units; the one miss is an OKF label error, a "character" with no skin.

**Decision:** the plan's guess that "KayKit may need almost no model use" is false as worded: residual is 17.6%, above the 10% bar. But the KayKit tier-3 job is 16 sheets, so it costs almost nothing. Kenney is where tier 3 matters: 14,068 residual units are numbered `tile_NNNN` files whose names say nothing. Its folder-role labels are 88% precise, below the 95% bar, so they need audit before they are trusted. LimeZu's cost is the sheets, which need the Phase 5 slicer before any tier-3 run.

**Proposed plan §5 changes:**
- Tier 1 for Kenney is pack, group and folder only; `assets.json` has no per-item category.
- Labels that come only from a folder role (0.7) are provisional until the audit.
- Rules carry an explicit precedence order, with name tokens above folder roles and multi-word phrases and head-nouns before single tokens. The one held-out cursor error was a conflict between two rules.
- Tier-3 budget is sized per pack from residual families (a few hundred sheets in total for these three, before LimeZu regions).

**Not run:** precision with images in view (I judged names only; Kenney's `towerDefense_*` could not be judged); Kenney facets; LimeZu interiors; accuracy against `asset-index/curated` regions, which are sheet-level.

**Lead rerun:** all three packs rerun; Kenney's summary is byte-identical; KayKit and LimeZu differ only in how tied tokens are ordered in the top-token lists, with identical counts.

## Spike S3: three.js viewer through a Tauri custom protocol (2026-11-17)

Measured as an emulation in the cloud container: headless Chrome 153 with software WebGL (SwiftShader), three 0.187.0. A small Rust server serves the viewer at `http://tauri.localhost` and the protocol handler at `http://pack.localhost`, the origins Tauri 2 uses on Windows. **Not run in Tauri or WebView2:** `tauri-shell/` is written but uncompiled, because the container lacks the GTK/WebKit libraries and I installed nothing.

**Number:** every row passed in emulation. Five cases loaded (Knight `.glb` and `.fbx`, crate `.gltf`+`.bin` and `.obj`+`.mtl`, Kenney animated `.glb`), with warm load at 13 to 59 ms median. 184 protocol requests, 0 errors, 0 Range requests. The Knight plays `Walking_A` from a separate animation file in both glTF and FBX: 0 unbound tracks, upper-arm bone moved 0.87 between t = 0 and 0.5 s, mixer advanced 2.0 s in 2 s. A 200 px mouse drag changed azimuth by 1.96 rad in all five cases. 50 load/dispose cycles: geometry back to 0, textures steady at 1, no growth. Security: 22 raw-path probes plus unit tests (`..` in every encoding, absolute, UNC, `::$DATA`, NUL, symlink file and directory escapes); none returned 200.

**Decision:** plan §6 holds, provisionally until Eric's Windows run. Adopt for Phase 6:
- **URL contract:** scheme `pack`, path-shaped URLs `http://pack.localhost/{pack_id}/{relative path}`, so the browser resolves `.bin`, textures and `.mtl` with no loader hooks. This differs from Iconarium's ID-shaped URLs, which were only used for `<img>`. The handler decodes once, rejects bad segments, canonicalizes, requires the pack root as prefix, allows GET/HEAD only, and sends `Access-Control-Allow-Origin` with `Vary: Origin`.
- **CSP baseline:** the architect's draft broke twice. GLTFLoader reads embedded GLB textures through `blob:` URLs, so `connect-src` needs `blob:`; and an inline import map needs a hash, which bundling with Vite removes. Working value: `default-src 'self'; script-src 'self'; connect-src 'self' blob: http://pack.localhost; img-src 'self' blob: data: http://pack.localhost; style-src 'self'`, plus Tauri's IPC origin, which was not tested.
- **Rendering defaults:** glTF first. FBX loads as one-sided Phong, so the Knight's one-sided cape disappears (I checked the screenshot). Force `DoubleSide` on FBX materials. OBJ: the viewer parses `mtllib` itself.
- **Clip pairing:** rig signature = hash of the sorted joint names; KayKit rigs and animation files match 23 = 23. Normalise names one way: three.js strips dots (`upperarm.l` becomes `upperarml`).

**Open, not blocking:** one texture remains after dispose and is never freed; source not identified. Playwright reports 76 aborted pack fetches that the server logged as complete 200s, and the content hashes match; cause unknown. Check both in WebView2 devtools.

**For Eric on Windows:** `spikes/s3-viewer/README.md`: `cargo tauri dev` with `?selftest=1`, one manual drag, an NTFS junction inside a test pack (expect 403), and note the real page origin and frame rate.

## Spike S2: headless 3D thumbnails (2026-11-17)

Measured in the cloud container: CPU only, no GPU, 2 vCPU, single thread. 200 models: 100 KayKit (20 rigged `.glb`, 80 static `.gltf`) and 100 Kenney (15 animated, 5 Nature Kit `.gltf`, 80 `.glb`); 369 CC0 files copied into the container, none into the repo.

**Number:** the pure-CPU Rust rasterizer (A′, 591 lines, `gltf` + `image` crates) renders a 256 px thumbnail in **19.3 ms p95 warm** (parse + render + PNG; median 1.8 + 7.3 + 0.3 ms). It matches three.js on every model: silhouette IoU min 0.982, median 0.9998; colour difference median 0.28/255. 0 panics on 200 models, 40 MB peak RSS. A 48-cell contact sheet projects to 0.54 s on one thread against Phase 4's 2 s target. three.js in headless Chrome (software WebGL) took 155 ms p95 warm and 662 ms p95 cold, including browser start.

**Decision:** adopt A′, a CPU rasterizer in Rust, as the headless thumbnail renderer for CLI and MCP. Do not build on `wgpu`. three.js stays as the app's interactive viewer only. Cache format: lossy WebP q80 (5 ms, versus 35 ms for lossless WebP, which is the only phase that pushes p95 past 50 ms). The cache is rebuildable per blob, so this is easy to change.

**Lead review of the sheets** (I viewed 03, 05 and 09; the engineer viewed 01, 02, 06 and 07; 04, 08 and 10 were not viewed by anyone): the two renderers are close to pixel-identical. Defects, with my verdict:
- 17 models fail the framing check in both renderers. The WP fitted the camera to bounding-box corners. The engineer's repair, fitting to projected vertices, fixes 16 of 17. The flagged cells I saw (044, 057, 083, 090, 091) look acceptable; the check's 60% and ±10% thresholds are too strict for asymmetric silhouettes. Phase 4 uses vertex fit.
- Id 86 (and 26), KayKit `Hill_Cliff_Tall_A` inner-corner pieces, show only slivers in both renderers. My reading: one-sided faces seen from behind at the fixed 45° yaw. Proposed Phase 4 rule: if coverage is under 3%, re-render from the opposite yaw.
- Ids 138 and 157: texture colour differs from three.js by about 19/255. The engineer's hypothesis is missing mipmaps in A′; not verified.

**Cannot be concluded here:** GPU or WebView2 speed (the software-WebGL times are an upper bound), native Windows I/O, high-poly and hostile models, and FBX-only items.

**Process note:** the engineer first tried to put a tar of the sample assets inside the repository folder for transfer; the permission check refused it, and it staged the files individually instead. Nothing from the asset folders reached the repo. Issue 3.

## Spike S1: identity replay v5 → v6.1 (2026-11-17)

**Number:** with the refined matching rule, 28,210 of 28,210 v6.1 files get exactly one ID and no v5 file whose bytes still exist is tombstoned. 25,102 unchanged, 2,679 moved (2,678 same key, 1 by blob only), 6 changed, 423 minted, 14 tombstoned. 38 of 38 checks pass; the lead reran `reconcile.py` and got a byte-identical report. Live SHA-256 equals OKF's v6.1 index for all 28,210 paths; the 10 extra live files are `.url` shortcuts.

**Decision:** adopt hash-first matching, with two amendments to plan §3 (proposed, not yet applied):
1. Rule 2 must claim each old file once. Read literally ("same blob for any representation → same asset"), it gives 8 Mystery Monthly 6 rig animations, byte copies of Adventurers files that still exist, the old files' IDs: 8 IDs end up on two paths. Refined: a blob match counts only while the old path is unclaimed; exact same-key matches are claimed first.
2. Sub-packs (the top folders inside a pack) need identity too, and it cannot come from the folder name. Inherit the slug of the previous folder whose blob set overlaps by Jaccard ≥ 0.9, else mint a new one. Measured separation: lowest inherited 0.975 (Dungeon Remastered → Dungeon Pack), highest new 0.022 (MM6). The slug text is a historical label from first import.

**Also measured:**
- Hashing is not the cost. In RAM, BLAKE3 ran at 3,623 MB/s and SHA-256 at 1,904 MB/s (Dungeon Pack, 76 MB). Through this VM's folder mount the whole pass took about 6 minutes for 1.42 GB: reads summed to 16.6 s, and the rest is roughly 12 ms per file of walk, open and stat overhead. The engineer's report line "86 MB/s" counts read time only. S5 must measure native Windows rather than this mount.
- Crude logical rollup (format folder and extension stripped): 5,698 groups, 5,510 carried. It does not reproduce OKF's 4,778; grouping is Phase 1 work.

**Not run:** cold-cache read; clean reinstall from `requirements.txt`.

**Process notes:** `nohup … &` started from `device_bash` was killed when the call ended (lesson 2); the engineer resumed the hasher in foreground chunks. Phase 0 has no `qa-verifier`; the lead reran the check.

## Session: 2026-11-17: role check and tracking set-up

**Environment this session ran in** (it affects what the numbers below mean):
- Lead: a Claude cloud session, not `claude` on Windows. It reaches the repository through a Linux VM on Eric's machine with the connected folders mounted (2 vCPU, 3 GB RAM, Python 3.10, Node 22, no Rust toolchain; rustup is blocked by the network allowlist). A separate cloud container has Rust but sees only files copied into it.
- File reads from `C:\resources\game-assets` go through the VM's folder mount, so I/O timings are slower than native Windows.

**Role check:**

| Check | Result |
|---|---|
| Discovery of the ten roles by a real Claude Code session | **Not run.** This session's subagent list is fixed at start and comes from the cloud workspace, not from `C:\Projects\assetarium\.claude\agents`; asking for `asset-architect` returned "Agent type not found". `claude -p` in the VM is disabled ("claude is not enabled in this environment"). Still to do on Windows: agent-team.md §6 steps 1 to 3 |
| Static check against the current subagent documentation (code.claude.com/docs/en/sub-agents) | Pass, all ten: `---` is the first line, LF endings, ASCII only, `name` matches the filename and has no `:`, every field is a documented field, `model` values are valid, no colon in any `description` |
| `asset-architect`, emulated (general-purpose subagent, role body as prompt, `model: opus`) | Ran on Opus 5.5 (`claude-opus-5-5`, from its own system prompt). Read `docs/plan.md` through the device shell and listed the five §10 decisions correctly. Wrote nothing |
| `core-engineer`, emulated (`model: sonnet`) | Ran on Sonnet 5.5 (`claude-sonnet-5-5`). Ran `git log -1` and `ls` in the repository. Wrote nothing |

**Defect found and fixed:** the four engineer files set `isolation: worktree`. A frontmatter value cannot be switched off per call, so `core-engineer` would always run in a worktree, which contradicts "Phase 0 is serial, no worktrees" in `docs/agent-team.md` and would put spike code on a side branch. Removed it from the four files; the lead passes `isolation: worktree` on each engineer call from Phase 1. `CLAUDE.md` and `docs/agent-team.md` (roster, §3, §6) updated to match. Issue 2.

**Not verified:** whether `effort: low` is applied to Haiku in `pack-intake` and `asset-classifier` (the documentation says available levels depend on the model). Check in the `claude --debug` log on the first real run.

**Choices made under ambiguity:**
- The handoff said nothing had been committed, but `main` already had `e36e1fa initial commit` (Eric, 06:01 today) with the plan, `CLAUDE.md` and the role files. I kept it and committed on top rather than rewriting history. `docs/handoff-prompt.md` was untracked; it is committed with the tracking files.
- Spikes are throwaway, so they are written in Python where the VM can run them against the real files. Where a spike's answer depends on Rust or on Windows, it says so and the number is labelled with where it was measured.
- Commits from the VM use Eric's author identity from `e36e1fa`, passed per command; no git config was changed.
