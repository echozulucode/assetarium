# Lead brief: WP-78 (2026-12-21)

Source: Eric's requests of 2026-12-21, after the dependency and W1 maintenance commit `462501b`. Base: `main` at `462501b` (`codex/assetarium-advisory-refresh` points at the same commit). The lead checked the facts below against the code at that commit and Iconarium at `9f248c9` (read-only). No asset folder was opened. Eric's decisions on D1–D4 (10:31) and the own-pack ruling (10:37) are recorded below; what was built is contract §19.27.8. The licence matcher was run on synthetic texts (E); Eric's own pack folders have not been opened.

| # | Request (Eric) | Section |
|---|---|---|
| 1 | "I just did some security updates" | A (baseline) |
| 2 | Review recent Iconarium updates | B |
| 3 | Our own right-click menu on items and packs, not the default one | C |
| 4 | Manage packs better, for example remove a pack | D |
| 5 | Full-screen preview with deeper zoom and basic 2D/3D tools | F |
| 6 | Adding a pack by hand without a version when there was no purchase | G |
| 7 | Licence detection does not seem to work | E |
| 8 | Version bump and release like Iconarium | H |

## Decisions (Eric, 2026-12-21 10:31 and 10:37)

Contract: §19.27 in `docs/implementation-plan.md`. Behaviour: the `@wp-78` feature files.

| # | Question | Eric's decision | What it means for the contract |
|---|---|---|---|
| D1 | What "Remove pack" does | "Just removes it from viewing and indexing… forgets about that folder. I do not want any of the files or folders in the pack deleted." | Remove **deletes nothing**: not the pack's asset folder, and not its catalog files. `pack.yaml` gets `status: removed` (and `removed: <date>`). The index drops the pack's rows, and `roots.toml` forgets its folder. The ledger stays in place, so IDs and handles stay reserved (contract §3) and **Restore** is just clearing the status and locating the folder again (D) |
| D2 | A release added without a version | "Allow no version to be valid" | An empty version is valid in the CLI and the GUI. It is shown as "no version" everywhere. A release still needs a file name and an order, so the catalog keeps an internal key `0+YYYYMMDD` (`.2` for a second one on the same day) that is never shown as a version. That key sorts before any real version (`natural_cmp`, `update/stage.rs:1670`), so a later "1.2" needs no `--seq` (G) |
| D3 | Release channel for the updater | "It is public now. Follow Iconarium's approach" | GitHub Releases on `echozulucode/assetarium`; updater endpoint `https://github.com/echozulucode/assetarium/releases/latest/download/latest.json`; draft releases; Iconarium's workflows (H) |
| D4 | Full-screen preview | "Let's try that" (in-app overlay) | Full-window overlay with F11 for native full screen (F). Revisit after Eric's first use (W14) |
| D5 | Licences that are detected without doubt | Lead, from Eric's report that KayKit and Kenney licences "are not detected at all or shown as unknown"; Eric (10:37): "Packs that I buy have a license. Packs that I build may not have one." So a pack can be marked as Eric's own: it is never flagged and never gets a detected licence (§19.27.2) | An unambiguous suggestion is **recorded automatically** at add and update (CLI and GUI), and once for every existing pack, marked as detected. This replaces the §19.24.3 rule "nothing is ever set without the user". Ambiguous or unidentified files are still never recorded (E) |

## A. Baseline after the security updates (no work; facts for the record)

- `462501b`: `rmcp`/`rmcp-macros` `=3.5.1` → `=3.9.0` and `rusqlite` 0.40 → 0.41 (lock 0.41.1). The commit cleared nine RustSec matches on the 19 December snapshot. Six maintenance notices and one glib soundness notice remain (status.md). Issue 36 and lessons 26 and 27 record the W1 fixes. `just ci` passed on Windows: 910 Rust and 315 UI tests.
- Same versions as Iconarium `9f248c9`: tauri 2.12.1, tauri-build 2.7.1, plugin-dialog 2.8.1, plugin-opener 2.7.0, rmcp 3.9.0, rusqlite 0.41.1, glib 0.18.5 (Linux webkit2gtk stack only).
- `npm audit` today (all dependencies): 0 findings. `package-lock.json` was not refreshed in `462501b`, while Iconarium's `ab92603` refreshed its lock. A lock refresh within the current ranges is optional and goes in 78R, not in this baseline.
- Every WP-78 package starts from `462501b`. A dependency change in WP-78 is exact-pinned and named in the contract (constraint below).

## B. Iconarium changes since our copy (`0f051f3` → `9f248c9`) and what to carry over

| Iconarium commit | Change | For Assetarium |
|---|---|---|
| `048575e` "mcp cleanup" | MCP parameters accept a number where a string reference is expected, and a single value where a list is expected (`StrOrNum`, `lib_ref`, `lib_refs`). The advertised schema stays a plain string or array. Test `library_refs_accept_numbers` | **Port (78S).** `read_tools.rs` takes `packs`, `kinds`, `categories`, `tags` and `formats` as `Vec<String>`, and `preview_tools.rs` takes `ids` the same way. A model that sends `"packs": "kaykit"` gets a deserialization error today. Accept one-or-many and number-or-string; keep the schema; add the same kind of test |
| `ab92603` dependencies | rmcp 3.9.0, rusqlite 0.41; a `SLOT` mutex so pathological timing tests measure one worker at a time | rmcp and rusqlite: already done in `462501b`. The mutex: Assetarium did the same for preview readers (lesson 27). **Apply the pattern to issue 30** (timing-sensitive tests fail under load): 78C serializes the measured section of each timing test |
| `9f248c9` 0.1.1 | `tauri-plugin-updater ~2.14.1` and `@tauri-apps/plugin-updater ~2.14.1` kept on one line; version 0.1.1 through `just bump`; script helpers (`scripts/thumbnail-radio.mjs`, `scripts/e2e/watcher.mjs`) with `node --test` added to `npm test`; Excalidraw font coverage reads the DOM (Iconarium only) | Updater pins: adopt in H. Our `scroll-perf.mjs` diverged and has no size radio, so no selector fix is needed. Script tests: optional in 78R |
| Older, never copied (`1975333`, `6aff95a`, `816212a`) | `tools/bump-version.mjs`, `tools/updater-key.mjs`, `tools/set-updater-pubkey.mjs`, `src-tauri/tauri.unsigned.conf.json`, `.github/workflows/{ci,release,release-dry-run}.yml`, updater and process plugins, `stores/updateStore.ts` with a dot on the settings button | **Port (H).** Assetarium has only `tools/ensure-deps.mjs` and `tools/stage-cli.mjs`, no `.github/`, and no updater |
| Iconarium `AssetCard`, `AssetContextMenu`, `viewer/ViewerContextMenu` | A card menu and a viewer menu (document and region items) | The card menu is already in Assetarium. Copy the viewer menu pattern for F |

## C. Our context menus everywhere (78U)

**Today:** only grid cards have our menu (`AssetCard.onContextMenu` → `AssetContextMenu`, checked as W6). Every other surface falls through to the WebView2 default menu (Back, Refresh, Save as, Print, Inspect), and so does empty space. That includes the folder tree's pack and folder nodes (`FacetsPanel` `FolderNode`), the Pack facet, Packs dialog rows, related-list rows, the detail panel and the viewers. Iconarium has no global handler either.

1. **Global rule.** One `contextmenu` listener on `document` cancels the default menu, except:
   - in editable fields (`input`, `textarea`, `[contenteditable]`), where our text menu (Cut, Copy, Paste, Select all) replaces the default one, so nothing shows "Inspect";
   - in dev builds (`import.meta.env.DEV`) with Shift held, where the default menu stays reachable for Inspect.
   Selected text outside a field gets a one-item menu (Copy).
2. **Asset menu on every asset surface:** grid card (exists), related rows, the detail panel header and the viewer. Items, in this order:
   - Open preview (F);
   - Copy path, Copy handle, Copy ID;
   - Show in Explorer;
   - Import into project…;
   - Edit tags…;
   - Show in folder tree (sets pack and folder filters);
   - Show details.
   The multi-select variant stays as it is and adds Edit tags…. Disabled items say why ("desktop app").
3. **Pack menu:** folder-tree root nodes, Pack facet entries and Packs dialog rows, plus a `⋯` button on each row for mouse and keyboard users. Items:
   - Filter to this pack;
   - Show in Explorer (disabled when the root is missing);
   - Copy pack ID;
   - Edit details… (D);
   - Licence…;
   - Update… or Review staged;
   - Locate… (when missing);
   - Run ▸ Analyze, Thumbnails, Classify;
   - Forget folder on this machine;
   - Remove pack… (danger, last, separated).
4. **Folder menu** (tree nodes below a pack): Filter to this folder, Show in Explorer, Copy folder path.
5. **Viewer menu** (Iconarium `ViewerContextMenu` pattern): Fit, 1:1, Reset view, Copy image, Save snapshot…, and the toggles that the toolbar already has.
6. **Keyboard:** Shift+F10 and the Menu key open the same menu on a focused tree node, row or viewer, as the gallery does now (`useGalleryKeyboard.ts:77`).
7. **One menu store.** Generalize `uiStore.menu` (`AssetMenuState {x, y, ids, primary}`) into a tagged union `{kind: "asset"|"pack"|"folder"|"viewer"|"text", …}` that one `Menu` host renders. The existing `buildItems` stays the source for asset items.

**Acceptance:** in mock and bridge, a right-click anywhere in the window never shows the WebView menu (the dev-build Shift exception aside). Each surface opens the listed items. Esc and outside clicks close the menu; focus returns. vitest covers the item lists and the global rule. New Windows check W13 confirms it in the real WebView2.

## D. Pack management (78C core and CLI, 78U GUI)

**Today:** packs can be added (WP-68), located, updated or staged (WP-69), and given a licence (WP-71). There is no remove, no detail edit and no per-pack job. `pack.yaml` `title` and `publisher` are set only at add.

1. **Remove pack** (D1: hide and forget; **no file or folder is deleted anywhere**).
   - `asset_catalog::ingest::remove_pack(cfg, &RemovePackRequest {pack, dry_run}) -> RemovePackReport`, under the catalog lock.
   - **Report first (dry run, always shown):**
     - assets, active and tombstoned;
     - registered projects whose `assets.lock` names IDs of the pack, with counts (reuse the §18.8 impact code);
     - kits and `tags.yaml` entries in **other** packs that name its IDs;
     - staged updates of the pack (kept, but they cannot be applied while the pack is removed);
     - a running `pack`/`update`/`analyze`/`thumbs` job on it (blocks).
   - **Apply** (three writes, nothing deleted):
     - `pack.yaml` gets `status: removed` and `removed: <date>` through the structured writer (§4.9). Every other file under `packs/<p>/` stays as it is;
     - the pack's `roots.toml` entry is cleared ("forgets about that folder");
     - the index is resynced, so the pack's rows go from search, facets, the folder tree and MCP.
   - The pack's asset folder is **never opened for writing**: the same rule as every other command. Thumbnail and analysis caches are left alone (blobs can be shared).
   - The app never runs git. The result says the catalog has an uncommitted change.
   - **Invariants:**
     - the ledger stays in `packs/<p>/`, so the minter's `taken` set and the handle table still see its IDs and handles. A removed pack must not free them; a test proves it with a seeded minter forced to collide;
     - index builders, `doctor`, `analyze`, `thumbs`, `classify` and `pack update` skip a pack with `status: removed`;
     - `pack add` of the same slug is refused while the removed pack exists ("restore it, or choose another slug");
     - `resolve`, `sync` and MCP `get_asset` report an ID of a removed pack as `pack <p> removed on <date>`, not "unknown ID".
   - **Restore:** `restore_pack` clears `status` and `removed`, then asks for the folder (the `pack locate` check: a sample of files by size and hash) or leaves it unset. The index brings the pack back.
   - **CLI:** `pack remove <PACK> [--yes] [--json]`, which prints the report and needs `--yes` to apply, and `pack restore <PACK> [--root DIR]`. Exit codes as §9: 2 usage (no `--yes`), 3 unknown pack, 5 catalog lock. A running job on the pack gives exit 1 with a message, so no new code is needed.
   - **GUI:** Remove pack… opens a confirm dialog showing the report and the sentence "No files are deleted. The pack's folder and its catalog files stay where they are." When a registered project locks assets of the pack, typing the pack slug enables Remove; otherwise a plain confirm is enough. Restore sits in a "Removed packs" section at the bottom of the Packs dialog.
   - **MCP:** read-only. `list_packs` omits removed packs.
2. **Forget folder on this machine:** clears the `roots.toml` entry only. It is the machine-local half of remove and already exists in effect as "unset".
3. **Edit details:** title, publisher, homepage and rules through the `pack.yaml` structured writer (§4.9), as `set_license` does. A rules change warns "run `pack regroup` to apply", because grouping is never changed silently. CLI: `pack edit <PACK> [--title] [--publisher] [--homepage] [--rules]`.
4. **Per-pack jobs:** start analyze, thumbnails or classify scoped to one pack through the existing job runner (§19.24.1 cursors). One catalog job at a time still holds.
5. **Packs dialog:**
   - sort by title, assets or release;
   - a filter box;
   - a releases popover per pack (version, seq, date, files) read from manifest headers;
   - the `⋯` menu (C3).
   Width and layout follow the current dialog.

**Acceptance:**
- core tests prove that IDs and handles of a removed pack are never minted again, using a seeded minter forced to collide;
- remove, then restore, leaves every file under `packs/<p>/` byte-identical (a canonical `pack.yaml`) and no file under the pack's folder or the catalog is deleted or rewritten except `pack.yaml` (a test lists the trees before and after);
- an impact report lists a fixture project;
- Gherkin scenarios in `features/catalog/` are written for remove, restore and edit;
- bridge screenshots are taken of the confirm dialog and the removed-packs section.

## E. Licence detection (78C, 78U)

**Eric (2026-12-21):** "They are not being detected at all or shown as unknown. KayKit and Kenney have listed valid licences but they are not detected."

**What the lead found.** The text matcher is not the problem; the way detection is wired is.

1. **The detector works on these texts.** The lead ran the real `license.rs` at `462501b` (copied into a scratch crate; only `asset_core::facts::is_unprintable` was stubbed) against synthetic `License.txt` files modelled on the published Kenney (old and new wording) and KayKit wording. Every one suggests `CC0-1.0` from the deed URL. The guard's "not mandatory", "not a requirement" and "commercial projects" do not block it. Results are in `probe.txt` beside this brief.
2. **Nothing ever records what it detects.** Detection runs only in the add and update preflights and in Packs → Edit…, and §19.24.3 says it is never set without the user:
   - The runbook (`docs/runbooks/prototype.md` lines 45–69) adds KayKit from the OKF listing (names only, never a suggestion), updates it with the CLI, and adds the four Kenney top folders and both LimeZu packs with `pack add`, all without `--license`. The CLI only prints one hint line ("licence file found: … record it with --license …").
   - Nothing runs detection again later. So every pack shows "no license" in Packs and "license: not recorded" in the detail panel and MCP. That matches what Eric sees.
3. **Two real misses in the walk:**
   - **Depth.** Files below the first-level folders are never seen. A licence at depth 2 gives no candidate at all. The Kenney All-in-1 root (if added whole), and any sub-pack that keeps its licence in a subfolder, find nothing.
   - **UTF-16.** A UTF-16 `License.txt` is read through `from_utf8_lossy` and gives no suggestion. cp1252 is fine.
4. **Cap.** Collections with more than 32 sub-pack licences (KayKit, a Kenney top folder) hit the cap and say `complete: false`, but still suggest CC0 when the first 32 agree. A disagreeing file after the 32nd would be missed.

**Changes:**

| # | Change | Where |
|---|---|---|
| L1 | **Record unambiguous suggestions automatically (D5).** `pack add`, `pack update --apply` (CLI and GUI) record the suggestion when there is no licence yet: `license: {id, file, detected: <date>}` in `pack.yaml`. An existing licence is never replaced; a differing suggestion stays the `license_changed` note. `--no-license-detect` turns it off | `asset-catalog` ingest, CLI, app |
| L2 | **Backfill for existing packs.** `assetarium-cli pack license --detect-all [--yes]` and Packs → "Check licences": detect every pack whose folder is available and record the unambiguous ones (L1 rules). The report lists recorded, ambiguous, no file found, folder missing. The app runs it once on catalog open for packs with no licence and an available folder, and says what it recorded in a toast | `asset-catalog`, CLI, app |
| L3 | **Show what was found.** Packs dialog and detail panel: "CC0-1.0 · detected from License.txt" for detected licences, and for a pack with files but no id, "licence files found, not identified — Review…" instead of "no license". MCP: `license: CC0-1.0 (detected)` | UI, MCP text |
| L4 | **Depth ≤ 3**, root first, then path order; the walk stops at 20,000 entries per folder as today | `license.rs` |
| L5 | **Group identical texts.** Candidates with the same normalized text (BLAKE3) count once, so 80 identical Kenney licences use one slot. The cap applies to distinct texts. Disagreeing files are listed by group | `license.rs` |
| L6 | **UTF-16** with a BOM (LE and BE) is decoded before matching | `license.rs` |
| L7 | **Commercial and custom licences** (LimeZu, PDFs) are not auto-recorded. The Review dialog offers `LicenseRef-<publisher>-<pack>` with the file pre-filled | UI |
| L8 | **Round trip.** Set or detect, then the `license` facet count and `get_asset` show it (test) | `asset-catalog`, MCP |

**Evidence on Eric's machine (QA-12, read-only):** after L1–L6, run `assetarium-cli pack license --detect-all` (dry run, without `--yes`) on the real catalog. Record per pack: candidates, distinct texts, suggestion, depth of the files. KayKit 6.1 and the four Kenney top folders must come out as `CC0-1.0`. Nothing from the asset folders is copied into the repository; fixtures are synthetic.

**Acceptance:** a failing test first for each of L1, L2, L4, L5 and L6. All CC0 tests from WP-76 and WP-77 still pass. Synthetic fixtures modelled on the Kenney and KayKit wording, a 40-sub-pack collection, a depth-2 licence and a UTF-16 file come out as `CC0-1.0`.

## F. Full-screen preview (78U; 78A for raster sizes)

**Today:** viewers live in a 4:3 slot in the detail panel (`ViewerSlot`).
- Image and sheet: zoom 0.05–64× (`sheetMath.ts`), 1:1, fit, and a pixel grid from 8×.
- Raster (SVG, SWF, TMX, DXF, `.blend`): server renders at the view sizes 1024 and 2048 (`pickViewSize`).
- Model: OrbitControls with grid, axes, wireframe, reset, and clips.

1. **Open:**
   - the Maximize button on the viewer slot;
   - "Open preview" in the asset menu;
   - Shift+Enter on a selected card (Space and Enter are taken);
   - a double-click on the viewer.
   - Esc closes; F11 toggles native window full screen while the preview is open.
2. **Overlay** (D4): a full-window layer above the app.
   - It has a header (name, handle, format badge, pack and licence) and a collapsible facts sidebar (dimensions, triangles, materials, bones, clips, file size).
   - ← and → step through the current result order, so a pack can be reviewed without closing the preview.
   - While it is open, the detail-panel viewer unmounts. Only one WebGL context and one SWF frame lane are active.
3. **2D** (image, sheet, raster):
   - zoom presets, from fit and 1:1 up to 64× for images;
   - for raster kinds, zoom past the largest render shows pixels until the next size arrives;
   - a pixel readout under the cursor: x, y, RGBA and hex;
   - click to copy a colour;
   - background: checker, white, dark or a custom colour;
   - alpha-only view;
   - view-only flip and rotate by 90°;
   - smooth or nearest filtering;
   - copy image and save snapshot.
   - Sheets keep the slicer and frame playback.
4. **Deeper raster zoom (78A decides):**
   - add a 4096 view size served only to the overlay, under the §19.25.4 and §19.26.15 budgets (time, memory, fill);
   - a region render (`thumb ?r=x,y,w,h`) is deferred unless 4096 fails the budgets;
   - this changes `VIEW_SIZES` (§19.25.3), and the contract says whether render keys change;
   - SWF frames stay at 512 and 1024.
5. **3D:**
   - camera presets: front, back, left, right, top and isometric;
   - double-click a surface to set the orbit target;
   - frame the model (F);
   - turntable;
   - lighting presets: studio, neutral and flat/unlit;
   - shading: textured, clay and normals;
   - wireframe, grid and axes (they exist);
   - skeleton helper for rigged models;
   - a bounding box with dimensions in model units (handy against KayKit's grid);
   - background colour;
   - clip playback speed and a scrubber;
   - screenshot to the clipboard or a PNG.
   - The near plane and `minDistance` scale with the model radius, so close inspection does not clip.
6. Audio, font and material: no full-screen view (the button is hidden).

**Acceptance:**
- vitest covers the zoom, readout and step logic;
- bridge screenshots show a textured FBX, a 16 px sprite at 64× with the grid, an SVG at 4096, and stepping across ten assets;
- the overlay opens in under 300 ms on cached views.
- W14 (Windows): the overlay on a large textured FBX and F11.

## G. Add a pack without a version (78C, 78U)

- `pack add` and `pack update`: `--version` becomes optional, and no version is a valid release (D2). When it is absent, the release gets the internal key `0+YYYYMMDD` (with `.N` for a second one on the same day), taken from the injected `Clock`. The key names the manifest file and orders the release; it is never presented as a version.
- `pack add --from-manifest` and listing adds keep their version required, because a listing names a real release.
- Add pack and Update pack dialogs:
  - the Version field is optional, with the hint "Leave empty if this pack has no version (free or not purchased)";
  - the preflight still pre-fills `suggestedVersion` from the folder name when there is one; clearing it is allowed.
- Display: a release with no version shows "no version" (with the date it was added where there is room: "no version · added 21 Dec 2026") everywhere a release is shown: Packs dialog, detail panel, CLI text, MCP (`release: null`, `releaseKey` for the internal key). A user-typed version can never take the reserved `0+<8 digits>` form.
- **Unchanged:**
  - manifest format, ledger and IDs;
  - `seq` remains the only order;
  - a later update with a real version sorts after (D2 rationale) and needs no `--seq`.
- **Acceptance:** core tests for label generation and same-day collisions; a versionless add followed by an update to `1.0` without `--seq`; `versionProblem` accepts an empty value in the Add pack and Update pack forms only, and refuses a typed `0+<8 digits>`.

## H. Version bump and release (78R)

Port Iconarium's release engineering. The tags, pushes, GitHub secrets and the first release stay with Eric (CLAUDE.md: no publishing without being asked; plan: Phase 7 on hold).

| Piece | Source in Iconarium | Assetarium specifics |
|---|---|---|
| `tools/bump-version.mjs`, `just bump <x.y.z\|patch\|minor\|major> [--tag]`, `just check-version V` | same files | The three files are `package.json`, `Cargo.toml` `[workspace.package] version` (CLI `--version` and the MCP `server_info` follow `CARGO_PKG_VERSION`) and `src-tauri/tauri.conf.json`. `--tag` commits and tags locally and never pushes |
| Updater | `tauri-plugin-updater ~2.14.1`, `tauri-plugin-process`, `@tauri-apps/plugin-updater ~2.14.1`, `plugin-process`, capability entries, `plugins.updater` with `installMode: passive` | Exact pins (`=`) per our policy, on the 2.14 line for Rust and JS together (Iconarium `9f248c9`). Endpoint (D3): `https://github.com/echozulucode/assetarium/releases/latest/download/latest.json` |
| Signing keys | `tools/updater-key.mjs`, `tools/set-updater-pubkey.mjs`, `build` checks the key, `build-unsigned` + `tauri.unsigned.conf.json` | `just build` becomes the signed build. Today's unsigned `just build` becomes `build-unsigned`. `just updater-key` is Eric's one-time step; the private key never enters the repository |
| In-app update | `stores/updateStore.ts` (idle → checking → available → downloading → ready → error, all best-effort), dot on the settings button, version line | Same. Settings → About shows the app version and the CLI version from `cli_info` |
| CI | `.github/workflows/ci.yml` (windows-latest, toolchain 1.97.0, `just check`, `just test`) | `just ci`. Allow for the longer suite (910 Rust tests); cache with `Swatinem/rust-cache` |
| Release | `release.yml`: on a `v*` tag, a verify job (`check-version`, public key set), then a Windows build with `tauri-action`, a draft release, `updaterJsonPreferNsis` | Release notes name the per-user install folder, `assetarium-cli` on PATH and the SmartScreen warning. A draft release on purpose |
| Dry run | `release-dry-run.yml` (workflow_dispatch, installer as an artifact) | Same. Eric runs it before the first tag |
| Runbook | — | `docs/runbooks/release.md`: bump, dry run, tag, push, smoke-test the draft, publish |

**Acceptance:**
- `just bump patch` then `just check-version 0.1.1` passes, and a tampered file fails;
- a unit test for `updateStore` state changes;
- `just build-unsigned` works as today;
- the workflows pass `actionlint` (if installed) and are reviewed against Iconarium's;
- nothing is pushed.
- W15 (Eric): `just updater-key`, the dry-run workflow, and installing the artifact.

## Packages, roles and order

| Package | Role | Owns | Depends on |
|---|---|---|---|
| 78A | `asset-architect` (read-only) | Contract proposal §19.27: `status: removed` and restore; edit; the no-version release key; `VIEW_SIZES` 4096 and keys; MCP leniency; licence L1–L8 (`pack.yaml` `license.detected`, replacing the §19.24.3 "never set" rule) | Decisions D1–D5 (made) |
| Freeze | lead | §19.27 committed, `contract_version` bumped | 78A |
| 78C | `core-engineer` + `surface-engineer` (worktrees) | `asset-core` (`status: removed` in index builds; minter and handle table still see removed packs' ledgers), `asset-catalog` (remove, restore, edit, licence, version label), CLI commands, issue 30 timing slots | Freeze |
| 78S | `surface-engineer` | MCP one-or-many and number-or-string parameters; "pack removed" wording for IDs of removed packs | Freeze |
| 78R2 | `analyzer-engineer` | 4096 view renders within budgets (only if 78A keeps it) | Freeze |
| 78U | `ui-engineer` | `src/`: menus (C), Packs dialog and confirm (D), licence chips (E), overlay (F), versionless add (G), update UI (H) | Freeze; mock first, then the bridge |
| 78R | lead (`tools/`, `.github/`, `justfile`, `Cargo.toml`) + `ui-engineer` (`src-tauri/`) | Release engineering (H) | Freeze (D3 made) |
| QA-12 | `qa-verifier` | Gates at the merge SHA, bridge screenshots, hostile inputs for 4096 renders, remove and restore round trip, licence evidence re-run | Merge |
| FE-9 | `fresh-eyes-reviewer` | Review of WP-78 | Merge |

**Gate:** `just ci-core` and `just ci-ui` in the container, `just ci` on Windows (W1), QA-12 pass, FE-9 findings at High fixed. New Windows checks:
- W13: menus;
- W14: full-screen preview;
- W15: release dry run;
- W16: remove and restore on the real catalog, after a catalog commit Eric makes first.

## Out of scope

- Thumbnail and analysis cache garbage collection after a removal.
- Region renders, unless 4096 fails its budgets.
- MCP write tools for packs.
- Signing the installer with Authenticode.
- Publishing a release.

## Constraints (unchanged)

- Never write under `C:\resources\game-assets`, Iconarium or agentic-toolbox.
- No asset files in the repository; fixtures are synthetic, generated in tests.
- Pin exact versions.
- No paid API calls.
- Commit locally only. No tag is pushed and no release is created.
- No manifest, ledger, grouping or ID change unless the contract says why and Eric agrees. D1 and D2 are that agreement for this WP; neither changes the manifest or ledger format.
- Remove pack deletes nothing (D1): no file or folder under the pack's folder or the catalog.
- Lesson 25: parallel worktrees must not share one `CARGO_TARGET_DIR`, because same-named workspace artifacts overwrite each other. Give each worktree its own target dir and remove it at merge.
