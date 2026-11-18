# QA-2: Phase 2 acceptance at 62d01f7

Verifier: `qa-verifier` (emulated subagent), 2026-11-17. `git rev-parse HEAD` in the QA worktree = `62d01f70749deaafe81a4b9c507e1724f314d775`; no tracked file changed. The harness refused the verifier's own write of this file, so the lead wrote it from the verifier's hand-back, unedited in substance. `$HOME` is the Linux VM home.

## Result

All 8 checks pass. One medium defect (D1) and two low ones (D2, D3) were found while trying to break it. D1 is the same defect as FE-2 C1(b) and is fixed in WP-25.

| # | Check | Result |
|---|---|---|
| 1 | `just ci` | PASS: exit 0 in 5 m 25 s; fmt and clippy `-D warnings` clean; 307 passed, 0 failed, 0 ignored (`just-ci.log`) |
| 2 | Real packs, read-only | PASS: `kaykit-dungeon` (1,754 files, 328 assets) and `kaykit-furniture` (461 files, 89 assets); `doctor` clean; kinds model 366, image 49, source 2 = 417; collection not modified |
| 3 | Agent over MCP | PASS: Python JSON-RPC client (fails on any non-JSON stdout line; none occurred): initialize, tools/list (9 tools), search/get/resolve/list, `find_related`, two `import_assets` calls (13 + 9 files written, isError false) (`mcp-transcript.txt`) |
| 4 | Ten assets in the Godot demo | PASS: 22 distinct files on disk; lock has 10 assets and 30 file entries (the shared texture is listed per asset, written once); all 30 byte-identical to the pack; `assets.toml` and `assets.lock` list the same 10 IDs; `git status -uall` showed only `M assets.lock`, `M assets.toml`, `?? .gitignore`; `git check-ignore` matched 22/22; no absolute path in the three files |
| 5 | Fresh clone | PASS: `sync` wrote 22 files with identical sha256; second `sync` clean; `sync --check` exit 0 with no `ASSETARIUM_*` vars and an empty `HOME`; exit 4 for an unlocked ID, a deleted ignore line and a changed `dest` |
| 6 | Scope of writes | PASS: without `--allow-import`, 8 tools and no `import_assets`; imports into `$HOME/qa3/outside` and `godot-demo/../outside` denied, nothing written; stdout clean in every run |
| 7 | Lists and related | PASS: `taxonomy`, `folders` exit 0; `kits`, `tags` exit 3 with valid JSON; `related` family 5 variants; `--mode kit` exit 3; `--mode rig` exit 1 "not available before Phase 4" |
| 8 | Break attempts | 13 of 14 held; D1 failed |

Break attempts that held: `dest` with `..`, absolute, drive, `.git`, `.godot` (all denied, nothing written); handle selector stored as `handle =`; importing twice is a no-op; mixing handle and ID for one asset gives exit 5; hand-edited file left untouched with `sync` exit 5; deleted files restored by `sync`, reported by `sync --check --files` (exit 4); removing an entry deletes pristine files and keeps the edited one; simulated selector rebind exit 5; regex, path glob and `-exclude` queries; malformed tool arguments give clear errors; 300 files in one call rejected by the 200-file cap; a `dest` with `# [ ] !` and a space escaped correctly.

## The ten assets (all gltf)

| Need | Asset | ID | Pack |
|---|---|---|---|
| door | `wall_doorway` | `ast_r2bjtr1j` | dungeon (the `wall_doorway_door` leaf is OBJ-only) |
| torch | `torch_mounted` | `ast_sq7xkhx1` | dungeon |
| table | `table_long` | `ast_b0wk8x2n` | dungeon |
| chair | `chair` | `ast_8kf5tyce` | dungeon |
| barrel | `barrel_large` | `ast_pjk2mnb8` | dungeon |
| chest | `chest` | `ast_6szh6tt6` | dungeon |
| banner | `banner_patterna_red` | `ast_zp7d88s2` | dungeon |
| bookcase | `bookcase_double_decorateda` | `ast_7jt4c44j` | dungeon |
| rug | `rug_rectangle_a` | `ast_vm993y4j` | furniture, `dest = "assets/rugs"` |
| wall | `wall` | `ast_mnkxdzre` | dungeon |

## Defects

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| D1 | Medium | Changing an entry's `dest` (`import X --dest 'assets/ #lead'` then `import X --dest assets/other`, or editing `dest` and running `sync`) leaves the old copy on disk, reported `kept`, and drops its ignore line: `git status` shows it untracked, so `git add -A` would commit a commercial binary | Same as FE-2 C1(b); WP-25 |
| D2 | Low | The `sync` error for a hand-edited file says "pass overwrite", but `sync` has no `--overwrite`; one edited file also blocks restoring the other missing files | WP-25 |
| D3 | Low | The log goes to the platform data folder, not beside `ASSETARIUM_INDEX` | Accepted: matches Iconarium `logging.rs`, which the contract names; contract v3 says so |

## Deviations from the contract (not failures) and lead rulings

| Observation | Ruling |
|---|---|
| `tag_assets` is not registered even with `--allow-tagging`; implementation-plan §10 lists it as Phase 2 | Deferred to Phase 5 with the overlay-tag writer it needs (plan §8 Phase 2 does not list it); contract v3 |
| `license` omitted from `get_asset`/`list_packs` when none was recorded | Accepted: optional field, absent when unknown; contract v3 |
| Lock `src` is pack-root-relative; the §11 example has a pack-folder prefix | The code is right (the index stores pack-relative paths); the example is corrected in contract v3 |
| `search_assets` `limit: 0` returns 20 with no warning | WP-25: clamp to 1 with a warning |
| `"table long"` does not match `table_long` | As designed: a phrase is a literal substring; plain `table long` matches |
| Re-importing an already-listed asset is silent, exit 0 | As designed (idempotent) |
| All category counts 0 | Classification is Phase 5 |

## Not tested

A real Godot editor import and `.import` sidecars (no Godot on the VM; see issue for FE-2 M5); the 2026-07-28 stateless MCP protocol; Windows paths, long paths and junctions; `commit_assets = true`; concurrent sync or import during an MCP session (FE-2 M3, WP-25); the damaged-pack and hostile-name scenarios (no fixture pack); exit 4 for a locked hash that has left its pack; a genuine catalog-driven selector rebind; kit and sub-pack related modes on real data.

## Evidence

`just-ci.log`, `mcp-transcript.txt` (condensed; unredacted logs remain on the VM at `$HOME/qa3/transcript.txt` and `transcript-break.txt`), and `godot-demo/{assets.toml, assets.lock, gitignore.txt}` (same sha256 as the VM files). `$HOME/qa3/` is left in place on the VM.
