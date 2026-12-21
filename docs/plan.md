---
type: plan
project: "Assetarium"
status: active
version: 5
updated: 2026-12-21
phases:
  - id: 0
    name: "Spikes"
    status: complete
  - id: 0b
    name: "Contracts"
    status: complete
  - id: 1
    name: "Core and CLI"
    status: complete
  - id: 2
    name: "MCP and project import"
    status: complete
  - id: 3
    name: "Pack update"
    status: complete
  - id: 4
    name: "Analyzers and previews"
    status: complete
  - id: 5
    name: "Classification"
    status: complete
  - id: 6
    name: "Desktop app"
    status: in_progress
  - id: 7
    name: "Release and operations"
    status: pending
current_phase: 6
---

# Assetarium — High-Level Plan

**Windows checkpoint, 21 December 2026.** W1 passed on the local maintenance branch. Keep Phase 6 active for the remaining [Windows checks](runbooks/windows-checklist.md). Review the outstanding dependency warnings by platform before the release decision. Phase 7 stays on hold.

**Recommendation.** Build Assetarium as a new Rust workspace that copies Iconarium's architecture, but invert the build order: headless indexer and CLI first, MCP server second, desktop app last. Identify every asset by content hash and a minted ID, never by path, so pack updates and drive-letter changes cost nothing. Keep generated data in line-oriented files and SQLite, keep human and LLM judgment in a small overlay keyed by asset ID, and classify with rules first and a cheap model only for the remainder.

Companion document: [`agent-team.md`](agent-team.md) covers the agent team, its configuration and the orchestrator choice.

## 1. What I reviewed and what it changes

| Source | What is there | Consequence for Assetarium |
|---|---|---|
| `C:\Projects\20261006-svg` (Iconarium) | About 20k lines of Rust in four crates (`svg-core`, `iconarium-catalog`, `iconarium-cli`, `src-tauri`) plus a React 19 UI. SQLite index, BLAKE3, priority work queue, in-memory search catalog, contact-sheet previews, `rmcp` MCP server over stdio, `iconarium.yaml` sidecar, NSIS installer with updater | Reuse the shape almost unchanged. Two things to do differently: the CLI can only see libraries the app has opened and the headless `index` command was never built (M3), and metadata lives inside the library folder. Assetarium needs headless indexing from day one and metadata outside the publisher's folder |
| `C:\resources\game-assets\asset-index` (June) | 243,885 files across five collections, about 2.8 GB. One YAML record per file; KayKit alone is 21 MB of YAML. IDs are `sha1(lowercased relative path)`. `source_root` is an absolute `C:\` path. Tags are path words, including `1`, `assets`, `fbx`, `unity` | Three of the four problems you named come from this design: IDs break on rename, paths depend on the drive, and records are files rather than assets. The `curated/` and `annotations/` layer (modular building kits, tile roles) is the part worth keeping |
| `...\The Complete KayKit Collection v5\okf-kaykit-assets` (August) | Not in your notes, and stronger than `asset-index`: SHA-256 of all 28,210 files, 22,766 unique payloads, 291 duplicate groups, 4,778 logical assets, 18,219 companion-file links, 31 rig signatures, 374 animation clips, a `kaykit_resolve_asset_files` MCP tool, and a v5 → v6.1 change-impact record | This already proves the model Assetarium needs, for one publisher. Generalize it; use it as the test oracle for Phase 1; keep it as the knowledge layer (import guidance, rig compatibility) that Assetarium links to rather than replaces |
| `...\The Complete KayKit Collection v6.1` | 28,220 files, 1.42 GB, 22 packs. 17,848 model files collapse to about 4,775 logical assets; 4,320 of those ship in exactly four representations (`fbx`, `fbx(unity)`, `gltf` + `.bin`, `obj` + `.mtl`). License is CC0 | The gallery and the MCP server should show about 4,800 things, not 28,000. "Logical asset with representations and companions" is the core record |
| The folder named `...KayKit Collection v5` | Now holds v6.1 content plus the OKF repo | You have two copies of v6.1 on disk under different names. Content hashing makes that harmless; a path-based index would double-count it |

### Measured: what a pack update actually changes

I replayed v5 → v6.1 using the June index (path and size per file) against the current v6.1 folder.

| Measure | Count |
|---|---|
| Files before / after | 27,809 / 28,220 |
| Same path and same size | 25,108 |
| Old paths that no longer exist | 2,699, all inside three renamed pack folders |
| Of those, found under the new folder name with the same filename and size | 2,680 |
| Actually changed or removed | 19 |
| New in v6.1 | about 430 (409 are Mystery Monthly Series 6) |
| IDs broken by the old path-derived scheme | 2,699 (9.7% of the collection) |
| IDs a content-hash scheme has to mint | about 430 |

This comparison used filename and size, not hashes. It agrees with the SHA-256 pass recorded in your OKF repo (421 fresh payloads out of 28,210, lessons `20260808-007` and `-008`). Through the sandbox mount, SHA-256 of one pack (1,754 files, 76 MB) took 13.6 s, so a full native BLAKE3 pass over the whole collection is minutes, not hours.

## 2. Product decisions

| # | Decision | Recommendation | Why |
|---|---|---|---|
| D1 | Relationship to Iconarium | New repo, same stack (Rust, Tauri 2, React 19, SQLite, `rmcp`). Copy patterns and files; do not share crates yet | Sharing crates now couples two release trains before the common part is known. Extract a shared crate after Phase 4 if the overlap is real |
| D2 | Build order | Core and CLI → MCP and project import → pack update → analyzers and previews → classification → desktop app | The MCP server is your top priority and needs no UI. Search and path resolution are useful to an agent before any thumbnail exists |
| D3 | Unit of record | Logical asset, with representations (formats), companions (`.bin`, `.mtl`, textures) and optional regions (a tile inside a sheet) | Matches how assets are used and cuts the visible catalog by roughly 6× on KayKit |
| D4 | Identity | Content hash per file (BLAKE3). Asset IDs are minted once and stored in a ledger, never re-derived | Section 3 |
| D5 | Location independence | The index stores `pack + relative path`. Absolute roots live only in a machine-local config. Packs are recognized by content fingerprint if a folder moves or is renamed | Section 4 |
| D6 | Where metadata lives | A separate catalog folder under version control, outside the publisher's folders | Updates replace publisher folders. Anything written inside them is lost or blocks a clean replace |
| D7 | Index formats | NDJSON for generated bulk data, YAML for hand-edited files, SQLite as a rebuildable query index | Section 4 |
| D8 | Classification | Deterministic rules first, cheap model for the remainder, cached by content hash, run as a CLI stage rather than inside a coding agent | Section 5 |
| D9 | Getting assets into a game project | `assets.toml` and `assets.lock` committed; asset files copied by `assetarium-cli sync` and gitignored | Keeps commercial packs out of repos and makes imports reproducible |
| D10 | 3D preview | three.js orbit viewer in the app. Headless thumbnails from a small Rust renderer for glTF, decided by a spike | Section 6 |

## 3. Identity and update model

| Entity | Identified by | Lifetime |
|---|---|---|
| Blob | BLAKE3 of the file bytes | Immutable. Thumbnails and analysis are cached per blob, so duplicates are processed once |
| Pack | A slug you assign once, such as `kaykit-complete`. Never derived from a folder name | Permanent |
| Sub-pack | A slug minted at the first import of a top-level folder inside a pack; later releases inherit it by content overlap (blob-set Jaccard ≥ 0.9), never by folder name | Permanent; the slug text is a historical label |
| Release | Pack plus version, with a manifest of `relative path → blob` | One per update you ingest |
| Asset | Minted ID such as `ast_7k3f9q2m`, recorded in the pack's ledger | Permanent. Removed assets are tombstoned, not deleted |
| Handle | Readable alias such as `kaykit-complete/dungeon/banner_blue` | May change; old handles redirect |
| Region | Asset ID plus a rectangle or tile coordinate inside a parent image | For sprite sheets and tilesets |

Rules:

1. Nothing a publisher controls goes into an ID. Folder names carry marketing labels and version suffixes that change without content changing (`Dungeon Remastered 1.1` → `Dungeon Pack 1.1`, `Series 4` → `Series 4 (1.1)`). Your OKF lesson `20260808-003` says the same.
2. On update, match in this order, and claim each old file at most once: same key and same blob → unchanged. Blob of an old file not yet claimed → moved (prefer the same sub-pack). Same key, old file not yet claimed, different blob → same asset, flagged "content changed". Otherwise mint a new ID. Old files left unclaimed are tombstoned. Assert that no old ID lands on two new paths. (Spike S1: the literal "same blob → same asset" rule gave 8 byte-copied Mystery Monthly 6 files the IDs of Adventurers files that still exist.)
3. Tags, categories, kit membership and human review attach to the asset ID and carry forward automatically. Only assets with new payloads go back to classification.
4. A release manifest is kept for every version you ingest, so a diff never needs the old files on disk. The v5 folder being overwritten is exactly the case this covers.

Update workflow, one command (`assetarium-cli pack update kaykit-complete --from <folder or zip>`):

| Step | Output |
|---|---|
| Hash the new release | `releases/<version>.manifest.ndjson` |
| Diff against the previous manifest | Report: unchanged, moved, changed, added, removed, with counts per sub-pack |
| Reconcile the ledger | IDs carried forward, new IDs minted, tombstones written |
| Queue reclassification | Only new or changed payloads |
| Impact report | Which registered game projects have an `assets.lock` entry that moved, changed or was removed |
| Human gate | Nothing is applied until you accept the report |

## 4. Folder structure and index formats

### Source repository

```text
assetarium/
  crates/
    asset-core/         scanner, hashing, manifests, pack and release model, ledger, SQLite index, search
    asset-analyze/      per-format metadata: glTF, OBJ, FBX envelope, PNG and sheets, audio, fonts
    asset-render/       thumbnails and contact sheets (2D, waveform, headless 3D)
    asset-catalog/      read side for tools: multi-pack search, filters, DTOs, resolve, sync
    assetarium-cli/     `assetarium-cli` binary: commands plus `mcp` (rmcp over stdio)
  src-tauri/            app shell: commands, work queue, protocols, watcher
  src/                  React UI: gallery, facets, 3D viewer, audio player, sheet slicer
  rules/                publisher rule packs (kaykit, kenney, limezu) and the default taxonomy
  datasets/             deterministic test libraries, including pathological inputs
  docs/                 plan, status, issues, lessons (same layout as Iconarium)
  .claude/agents/       agent team
```

### Catalog (version-controlled, private, outside the asset folders)

```text
assetarium-catalog/
  taxonomy.yaml                         controlled vocabulary: kinds, categories, themes, styles
  packs/
    kaykit-complete/
      pack.yaml                         identity, publisher, license, rule pack, release list
      releases/
        5.0.0.manifest.ndjson           one line per file: path, size, blob hash, kind
        6.1.0.manifest.ndjson
      assets.ndjson                     ledger: minted IDs, representations, companions, status
      tags.rules.ndjson                 generated by rule packs
      tags.llm.ndjson                   generated by the classifier, with model and prompt version
      tags.yaml                         your overrides; always win
      kits.yaml                         curated groups: modular sets, assembly order, tile roles
    limezu-modern-interiors/
      ...
```

### Machine-local (rebuildable, never committed)

```text
%LOCALAPPDATA%\com.echozed.assetarium\
  roots.toml            where each pack lives on this machine
  index.sqlite3         query index built from the catalog plus analysis
  thumbs\<aa>\<blob>.webp
  logs\
```

### Formats

| File | Format | Written by | Why this format |
|---|---|---|---|
| `*.manifest.ndjson` | NDJSON, sorted by path | `scan`, `pack update` | Line-diffable, streamable, no 7 MB YAML document to parse. Git stores successive releases as small deltas. BLAKE3 always; SHA-256 too when `pack.yaml` sets `hashes: [blake3, sha256]` (on for KayKit, for linking to the OKF repo). Both come from one read, and hashing is negligible next to I/O (S1, S5) |
| `assets.ndjson` | NDJSON, sorted by ID | Ledger reconcile only | The one generated file that is not safe to regenerate from scratch, because IDs are minted. Guard it: refuse to overwrite without the previous ledger as input |
| `tags.rules.ndjson`, `tags.llm.ndjson` | NDJSON keyed by asset ID | Rules engine, classifier | Machine-written, large, replaceable per source. Each line records its source, version and confidence |
| `pack.yaml`, `tags.yaml`, `kits.yaml`, `taxonomy.yaml` | YAML | You, or an agent through the CLI | Small and hand-edited. Same parser and write discipline as `iconarium.yaml` (atomic write, unknown keys kept) |
| `index.sqlite3` | SQLite, WAL | App or `scan` | Derived. Delete it and rebuild from the catalog |
| `assets.toml`, `assets.lock` | TOML | You and `sync`, inside each game project | What the project wants, and exactly which bytes it got |

Keep generated and hand-authored files in separate files, never mixed in one. Your OKF lesson `20260808-001` records what happens otherwise.

Examples:

```yaml
# packs/kaykit-complete/pack.yaml
assetarium: 1
pack: kaykit-complete
title: The Complete KayKit Collection
publisher: Kay Lousberg
license: { id: CC0-1.0, file: License.txt, commit_to_repo: allowed }
rules: kaykit
releases:
  - { version: 6.1.0, manifest: releases/6.1.0.manifest.ndjson, files: 28220 }
```

```json
{"p":"KayKit Dungeon Pack 1.1/Assets/gltf/banner_blue.gltf","s":4183,"h":"b3:9f2c...","k":"model/gltf"}
```

```json
{"id":"ast_7k3f9q2m","handle":"kaykit-complete/dungeon/banner_blue","kind":"model","reps":{"gltf":"b3:9f2c...","fbx":"b3:51aa...","fbx-unity":"b3:0c7e...","obj":"b3:d410..."},"companions":{"gltf":["b3:77b1...","b3:e09d..."]},"first_seen":"5.0.0","status":"active"}
```

```toml
# roots.toml (this machine only)
[packs.kaykit-complete]
path = 'C:\resources\game-assets\The Complete KayKit Collection v6.1'
```

```toml
# assets.toml in a game project
[[asset]]
id = "ast_7k3f9q2m"        # or handle = "kaykit-complete/dungeon/banner_blue"
format = "gltf"
dest = "assets/props/"
```

## 5. Classification

Tags in the old index were path words. The replacement is a controlled taxonomy and three sources of tags, applied in order of trust.

| Tier | Source | Covers | Cost |
|---|---|---|---|
| 0 | File facts: extension, parsed metadata (mesh, skin and animation counts, bounds, image size, alpha, frame grid, duration, channels) | Kind, format, rigged, animated, dimensions, tile size | Free, deterministic |
| 1 | Publisher metadata where it exists. Kenney's `assets.json` is a file list (pack, group, folder) with no per-item category (S4) | Pack, group, folder, preview, license | Free |
| 2 | Rule packs per publisher: name grammar (`banner_patternA_blue` → base `banner`, variant `patternA`, color `blue`), folder roles, a stop list for words like `assets` and `fbx(unity)`. Fixed precedence: multi-word phrases, then the head noun, then single tokens, then folder roles; a name token always beats a folder role | Most category, variant, color and theme tags for well-named packs. Labels from a folder role alone are provisional until audited | Free once written |
| 3 | Cheap vision model on contact sheets, 24 to 48 assets per call, output constrained to the taxonomy | Whatever tiers 0 to 2 leave below a confidence threshold | Small; see below |
| 4 | Your overrides in `tags.yaml` | Corrections and kits | Your time |

Rules for tier 3:

- Run it as `assetarium-cli classify`, a batch job with a pluggable provider, not as a coding agent looping over files. An agent session carries its whole context on every call; a batch job sends one sheet and gets one JSON object.
- Cache on `blob hash + taxonomy version + prompt version`. An asset is never classified twice, and a pack update only pays for new payloads.
- Classify families, not files. One decision for `banner_*` covers its color and pattern variants.
- Every result records model, prompt version and confidence. Audit a random sample of about 200 per pack before trusting a run, and promote repeated model decisions into tier-2 rules.

Provider options:

| Provider | Fits when | Notes |
|---|---|---|
| Claude Haiku through the Batch API | Chosen | The Batch API is asynchronous and discounted 50% on input and output. At the Haiku 5.5 rates reported at launch, classifying on the order of 150,000 items at 24 per sheet is single-digit dollars. Check the pricing page before a large run |
| Local vision model through Ollama | You want it offline or free | Not chosen (section 10). If it is revisited, measure it against the same 200-sample audit |
| None | Packs with good names | Measured in S4: no publisher gets there. Residual families → sheets of 24: KayKit 372 → 16, Kenney 3,081 → 129 (mostly numbered `tile_NNNN` files), LimeZu exterior singles 118 → 5, plus LimeZu sheet regions after the Phase 5 slicer |

Budget tier 3 per pack from its residual families, and run the audit on rule labels too: S4's holdout precision was 98% (KayKit), 96% (LimeZu) and 88% (Kenney).

The spend that matters is review time, not tokens. That is why the taxonomy is fixed up front and the audit is part of the pipeline.

## 6. Preview and browsing

| Kind | Thumbnail | Interactive preview | Extracted metadata |
|---|---|---|---|
| 3D model | Three-quarter view render, cached per blob | three.js viewer: orbit, pan, zoom, grid and axes, bounds readout, wireframe toggle, animation clip picker | Triangles, vertices, bounds, materials, textures, rig signature, clips |
| Image, pixel art | Nearest-neighbor scaled | Zoom with pixel grid, background toggle | Size, palette, alpha |
| Sprite sheet, tileset | Sheet overview | Grid overlay, frame and tile selection, animation playback, copy tile coordinates | Tile size, grid, frame count |
| Audio, music | Waveform strip | Play, loop, scrub | Duration, sample rate, channels, loudness |
| Font | Sample text render | Type-your-own sample | Family, style, glyph coverage |
| Archive (`.zip`) | Icon | Contents listing | Treated as an un-ingested release; `pack add` extracts and hashes it |

The viewer prefers the glTF representation of an asset when one exists and falls back to three.js FBX and OBJ loaders. Search and filter syntax is Iconarium's (words, phrases, exclusions, globs, `re:`), with the query NFC-normalized first, plus facets for kind, pack, category, tag, format, rigged, animated, tile size and license, and a folder tree.

Headless 3D thumbnails (decided by spike S2): a CPU-only Rust rasterizer in `asset-render` (glTF via the `gltf` crate, z-buffer, Lambert plus ambient, base colour × texture × vertex colour, `KHR_texture_transform`, bind pose). It rendered 200 KayKit and Kenney models at 19.3 ms p95 for 256 px and matched three.js (silhouette IoU ≥ 0.982), with no GPU, so the CLI and MCP never depend on the app. `wgpu` is not used. Rules: fit the camera to projected vertices, not bounding-box corners; if coverage is under 3%, re-render from the opposite yaw (one-sided geometry); cache as lossy WebP per blob and renderer version.

Interactive viewer (spike S3, emulated; Windows run pending):
- The app serves pack files through a custom protocol `pack`, with path-shaped URLs `http://pack.localhost/{pack_id}/{pack-relative path}` on Windows (`pack://localhost/...` elsewhere). The browser then resolves `.bin`, textures and `.mtl` relative to the model with no loader hooks. The handler decodes once, rejects `.`, `..`, `\`, `:`, NUL and empty segments, canonicalizes, requires the pack root as prefix, allows GET and HEAD only, and sends `Access-Control-Allow-Origin` with `Vary: Origin`. It is a plain function over `http` types, shared with `resolve`.
- CSP baseline: `default-src 'self'; script-src 'self'; connect-src 'self' blob: http://pack.localhost <tauri ipc>; img-src 'self' blob: data: http://pack.localhost; style-src 'self'`. `blob:` in `connect-src` is required for textures embedded in GLB.
- FBX loads as one-sided Phong; force `DoubleSide`, or KayKit capes disappear. OBJ: the viewer reads `mtllib` itself.
- Clips pair with characters by rig signature: a hash of the sorted, normalized joint names (three.js strips dots from node names, so normalize one way).

## 7. CLI and MCP

The agent workflow is search → look → pick → resolve or import, the same loop Iconarium's server instructions describe.

| Tool | Purpose | Returns |
|---|---|---|
| `search_assets` | Query plus filters: kind, pack, category, tags, format, rigged, animated, folder | Ranked hits with ID, handle, kind, pack, tags, formats, why it matched |
| `preview_assets` | See candidates | One contact-sheet PNG with numbered cells and a text legend. Waveform strips for audio |
| `get_asset` | Details for a chosen asset | Representations, companions, geometry, rig and clips, license, kit membership |
| `resolve_asset_files` | Turn an ID or handle plus format into paths on this machine | Absolute paths for the model and every companion, checked to stay under the pack root |
| `list_packs`, `list_taxonomy`, `list_folders`, `list_kits` | Orientation | Counts and vocabulary |
| `find_related` | Variants, same family, same kit, clips compatible with a rig | Asset IDs |
| `import_assets` (opt-in) | Copy into an allowed project folder and update `assets.toml` and `assets.lock` | Written paths, skipped items |
| `tag_assets` (opt-in) | Add or remove overlay tags | Updated tags |

Search engine (decided by spike S5): Iconarium's in-memory catalog, loaded from SQLite per process, plus a literal prefilter for globs. At 250,000 files: cold open 408 ms, 151 MB, p95 ≤ 42 ms in every query class (path globs 22 ms with the prefilter). SQLite FTS5 was faster on plain words but failed the substring, `re:` and Unicode classes, so there is no FTS table. Search returns logical assets by default; path globs and `re:` match against the paths of every representation of an asset; the CLI has `--files` for file-level results.

Carried over from Iconarium: read-only by default, write tools hidden unless enabled and scoped to named folders, filenames and descriptions treated as untrusted data, stdout reserved for JSON-RPC, short-lived SQLite connections, stale-cursor errors rather than shifted pages.

CLI commands mirror the tools and add the operations agents should not improvise: `scan`, `pack add`, `pack update`, `pack diff`, `classify`, `sync`, `sync --check`, `resolve`, `doctor`. A script in a game repo needs only `assetarium-cli sync`, which reads `assets.toml`, resolves through `roots.toml`, copies files and their companions, and verifies hashes against `assets.lock`.

## 8. Phases

| Phase | Deliverable | Exit evidence |
|---|---|---|
| 0. Spikes | S1 identity replay, S2 headless 3D thumbnail, S3 three.js viewer in Tauri, S4 rule coverage, S5 scale | Done 2026-11-17; numbers and decisions in `docs/status.md`. Still owed on Windows: S3 Tauri selftest, S5 `walk` |
| 0b. Contracts | Core types, manifest and ledger, SQLite schema, search API, CLI and MCP schemas, pack paths, taxonomy v1 | `docs/implementation-plan.md` contract v1 frozen 2026-11-17 after a fresh-eyes review (33 findings, all applied); Eric's approval pending |
| 1. Core and CLI | Scan, hash, manifests, pack registry, logical grouping, ledger, SQLite, search; `scan`, `search`, `show`, `resolve`, `doctor` | Reproduces the OKF repo's 4,778 logical assets and 18,219 companion links on KayKit. `resolve` still works after the pack folder is moved to another drive Done 2026-11-17: oracle match, moved-root pass, 238 tests (`docs/status.md`) |
| 2. MCP and project import | Read tools, `resolve_asset_files`, `assets.toml`, `assets.lock`, `sync` | An agent in a Godot test project finds and imports ten assets; no absolute path and no asset binary is committed Done 2026-11-17: QA-2 on real KayKit packs, FE-2 review fixed in WP-25, QA-2b re-verified at `a9c7989`, 325 tests (`docs/evidence/phase2/`) |
| 3. Pack update | `pack update`, `pack diff`, carry-forward, tombstones, impact report | Replay v5 → v6.1 from manifests reproduces S1 exactly (implementation-plan §5.6: unchanged 25,102, moved 2,679, changed 6, new 423, removed 14; 0 old IDs on two paths) and only new or changed payloads are queued Done 2026-11-18: both replays exact; the real folders on the VM give the same numbers (QA-3); fixes re-verified (QA-3b, WP-34) |
| 4. Analyzers and previews | glTF, OBJ, PNG, sheet, audio and font metadata; thumbnails; contact sheets; `preview_assets` | 48-cell sheet in under 2 s warm; pathological dataset passes without a crash Done 2026-11-18: 0.11–0.18 s warm, 0.95 s cold; pathological set without a panic (QA-4); FE-4 fixed (WP-45) |
| 5. Classification | Taxonomy, rule packs for KayKit, Kenney and LimeZu, `classify`, audit queue, kits migrated from `asset-index/curated` | Rule coverage and model residual measured per pack; audit accuracy recorded Done 2026-11-18 on subsets: LimeZu ME_Theme_Sorter 70.9 % (Python 71.4 %), KayKit 6 sub-packs 90.9 %, Kenney 2 kits 74.6 %; audits 17/20 on two samples (QA-5); full collections on Windows (issue 25); FE-5 fixed (WP-55) |
| 6. Desktop app | Gallery, facets, 3D viewer with rotation, audio player, sheet slicer, drag-out | Container gate passed 2026-11-18 after WP-65 and WP-66. At 250k files, search p95 was 133–176 ms on 2 vCPUs and scroll reached 58–59 fps. Windows W1 passed locally on 2026-12-21. W2–W12 remain pending. |
| 7. Release and operations | NSIS installer, updater, CLI on PATH, maintenance runbooks | Installed build passes the Windows validation checklist |

Phases 1 to 3 deliver your stated top priority without any UI work. Phase 6 can start in parallel after Phase 4 because the UI depends only on frozen contracts.

### Phase 0 spikes

| Spike | Question | Done when |
|---|---|---|
| S1 | Does hash-first matching keep IDs stable across v5 → v6.1? | A throwaway script reconciles the two manifests and reports carried, minted and tombstoned counts. The v5 files are gone, so take v5 hashes from the OKF repo's `sources/baselines` if they are there, otherwise fall back to path and size |
| S2 | Can a headless renderer produce acceptable 3D thumbnails? | 100 KayKit and 100 Kenney models rendered, timed and eyeballed |
| S3 | Does three.js load glTF, FBX and OBJ from a Tauri custom protocol with orbit controls and clip playback? | One rigged character plays an animation and rotates in the webview |
| S4 | How much do rules alone classify? | Rule pack run on KayKit, Kenney and one LimeZu pack; residual percentage per pack |
| S5 | Does the scan and search design hold at collection size? | 250,000-file scan time and search latency measured; decide in-memory catalog versus FTS5 |

## 9. Risks

| Risk | Mitigation |
|---|---|
| Logical grouping differs per publisher; LimeZu assets are tiles inside sheets, not files | Rule packs per publisher; region assets in the model from the start; OKF data as oracle for KayKit |
| Headless 3D thumbnails | Retired by S2 for glTF. FBX-only items still need a placeholder or the app's viewer |
| Assets with no glTF representation, such as FBX-only animation files. KayKit has 349 single-format items; how many are FBX-only is a Phase 1 count | Interactive preview through three.js; placeholder thumbnail until a renderer handles them |
| Untrusted files crash or escape the sandbox | Carry over Iconarium's limits and lessons 1, 2 and 4: bound depth and size before parsing, reject `..` and absolute URIs in glTF, cap image and archive expansion |
| License breach by committing commercial assets | `commit_to_repo` per pack; `sync` writes a `.gitignore`; `import_assets` allows a destination inside a git repo only if the pack allows committing or the managed `.gitignore` block is written in the same step (implementation-plan §11; consistent with D9) |
| Model tags drift between runs | Fixed taxonomy version, cached results, audit sample, promotion to rules |
| Windows path length; KayKit's changelog mentions it and the longest relative path is 142 characters | Long-path APIs in Rust; shorten on import, never in the source |
| First scan on Windows is dominated by per-file open cost (Defender). S5 projection: about 80 s serial at 0.3 ms per open, about 16 s with 8 threads | Open files in parallel; rescans stay stat-only (about 1 s); measure with `s5-bench walk` on Windows |
| Phase 0 never ran on Windows: role discovery, the Tauri protocol and NTFS behaviour are unverified | Eric runs agent-team.md §6, `spikes/s3-viewer/tauri-shell` selftest and `s5-bench walk` before Phase 6 depends on them |
| Regeneration destroys minted IDs or hand edits | Ledger guard; generated and authored files kept apart |

## 10. Decisions (confirmed by Eric, 2026-11-17)

| # | Question | Decision |
|---|---|---|
| 1 | New repo with copied patterns, or shared crates with Iconarium? | New repo with copied patterns. Revisit a shared crate after Phase 4 |
| 2 | Catalog as its own private git repo, outside the asset folders? | Yes. Working location `C:\Projects\assetarium-catalog`, created when Phase 1 first needs it |
| 3 | Classifier provider | Claude Haiku through the Batch API. Local Ollama is not in scope for now |
| 4 | First consuming engine for `sync` and import conventions | Godot 4 |
| 5 | Retire `asset-index` after migrating `curated/` and `annotations/`, and keep `okf-kaykit-assets` as the knowledge layer and test oracle? | Yes to both |
| 6 | Phase 0 amendments to §3, §4, §5, §6, §7 and §9 (spikes S1 to S5, results in `docs/status.md`) | Approved 2026-11-17 |
| 7 | MCP search: logical assets or files by default? | Logical assets; `--files` in the CLI (lead's reading of the approval, 2026-11-17) |
| 8 | SHA-256 alongside BLAKE3 in manifests? | Per pack, opt-in through `pack.yaml`; on for KayKit (lead's reading of the approval) |
| 9 | Fresh-eyes review of the contracts before Eric's review? | Yes |
| 10 | Contracts v1 and plan §9 wording | Approved by Eric 2026-11-17 |
| 11 | Build route while Eric's Windows machine is unavailable | Cloud container clone, git worktree per work package, commits fast-forwarded to `C:\Projects\assetarium` through git bundles; real-data checks with static Linux builds on the VM; nothing pushed (lead, 2026-11-17) |
| 12 | Phase 1 review outcome | Contract v2 (implementation-plan §16): 16 FE-1 findings fixed; sibling companions capped at 64 FBX per folder; refs cache self-heals from roots (lead, 2026-11-17) |
| 13 | Repository license | MIT, same as Iconarium (Eric, 2026-11-17 21:53); `publish = false` stays (no crates.io release) |
| 14 | Start Phase 2 | Eric, 2026-11-17 evening: "plan the next work package and assign to the team and begin" while he is away for a day |
| 15 | Phase 2 review outcome | Contract v3 (implementation-plan §17): `tag_assets` moves to Phase 5; the managed `.gitignore` block is computed from disk plus lock; import never deletes; project lock; rollback on failure (lead, 2026-11-17). Phase 3 waits for Eric |
| 16 | Start Phase 3 | Approved by Eric 2026-11-17 21:42 |
| 17 | Issue 18 (old copies after `import --dest` moves) | Option C: re-importing a listed asset with a new `dest` deletes its old copies in the project when they still match the old lock. Never touches pack folders (Eric, 21:53: agreed on the condition that pack files are never moved or deleted, which invariant I5 already guarantees) |
| 18 | Issue 20 N3 (`sync --check` and git) | Option C: when git is present and the project is a repository, `git check-ignore` every locked file and `git ls-files` for tracked asset files; otherwise the text check, with a note (Eric agreed, following 17) |
| 19 | How KayKit first enters Eric's real catalog | v5 first, from the OKF listing with references borrowed from the v6.1 folder, then `pack update` to 6.1.0, so IDs and `first_seen` carry the history. KayKit is not in the real catalog yet, which has not been created (Eric, 2026-11-17 22:30). Done after the Phase 3 gate, on Windows or through the VM with resumable hashing |
| 20 | Revival of a removed asset that returns | Contract §18.5 as proposed: same sub-pack and key, else same primary hash. Eric: either rule is fine (2026-11-17 22:30) |
| 21 | Work through Phases 4-6 while Eric is away | Eric, 2026-11-17 22:41: "Keep working through the next phases since I am away. I want to try a fully featured prototype when I get back." Phase gates stay (QA and fresh-eyes review per phase) but no longer stop for Eric; paid API jobs (Haiku batch) are built and tested offline, not submitted |
| 22 | Catalog location | Eric keeps his real catalog at `C:\resources\asset-index` (machine-local `config.toml`), on purpose (2026-11-19 20:58). It is a separate folder from the retiring `C:\resources\game-assets\asset-index`. The `C:\Projects\assetarium-catalog` name above is the example in the runbooks, not a rule |
| 23 | WP-71/72 open questions (contract §19.25) | Q1 (a) STL/3DS stay standalone assets; Q2 (a) Tiled maps only reference their tilesets in analysis facts, never as grouping companions; Q3 (a) new Tier-0 kinds `vector`, `drawing`, `tilemap`, `tileset`, `material`. All three are the reversible defaults; told to Eric 2026-11-20, no objection |
| 24 | Rig compatibility | A rig with fewer joints is `compatible` with a larger one when its joints are a strict subset and it has at least max(2, ⌈n/2⌉) of them (§19.24.2). Identity (`rig_signature`) unchanged |

## Errors encountered

| Date | Error | Resolution |
|---|---|---|
| 2026-11-17 | Role files not loadable in this cloud session; `claude -p` disabled in the VM | Static check plus emulated runs; real discovery left to Eric (issue 1) |
| 2026-11-17 | `nohup` jobs in the VM shell die when a call ends (180 s cap) | Resumable work in foreground chunks; oracle built with `--state/--budget-secs` (lesson 2) |
| 2026-11-17 | rustup cannot download the pinned 1.97.0 channel in the container | `RUSTUP_TOOLCHAIN=stable` (same 1.97.0), pin unchanged (issue 5) |
| 2026-11-17 | WP-00 commit included `target/` (a `.gitignore` substring check matched `spikes/**/target/`) | Amended before any transfer; `/target/` added explicitly |
| 2026-11-17 | Container disk filled to 100% by per-worktree build caches during WP-16 | Deleted merged worktrees' target dirs; workers told to rerun; lesson 5 |
| 2026-11-17 | Delete permission on the repo folder lost after session restarts; git left lock files and a half-applied fast-forward | Re-requested permission, verified stray files against the incoming commit, retried (lesson 4) |
| 2026-11-17 | Session restarts stopped background agents mid-task twice | Agents resumed from transcripts; worktrees and caches survived |
| 2026-11-17 | WP-21 and WP-22 merged cleanly but did not compile together (status type, logging signature) | Lead fixed at merge; lesson 15 |
| 2026-11-17 | The harness refused QA-2's write of its own report file | Lead wrote `report.md` from the verifier's hand-back |
