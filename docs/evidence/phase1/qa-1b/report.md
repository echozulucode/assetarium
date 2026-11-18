# QA-1b: Phase 1 re-verification at c1585ee944f0e371fb83c5c9c4163ba48fecdb83

HEAD in /work/wt/qa-1b equals the assigned commit; no tracked file changed. Contract v2.

| # | Check | Result |
|---|---|---|
| 1 | `just ci` | PASS. exit 0, 238 tests passed, 0 failed, 0 ignored, fmt and clippy -D warnings clean |
| 2 | oracle, fresh state, v6.1 + OKF, S1 manifest | PASS. status match, exit 0, 62.9 s. model assets 4778/4778/OKF 4778; file_refs 18219/18219 (4324/4437/4659/4799); unresolved 0; keys missing/extra 0; format mismatches 0; collisions 0; read errors 0; files 28210 |
| 2b | via_sibling before vs after | before (QA-1, 34bbfed): 49224 companion rows over 364 files. after: 2374 rows over 146 files. assets_total 5448 -> 5666 (standalone keys now keep extension). sibling_capped_folders is NOT in the oracle report, so whether/how many folders hit the cap is not measured; from the S1 manifest, 46 folders hold more than 64 .fbx (upper bound), consistent with the drop |
| 3 | smoke, v6.1 Dungeon 1.1, fresh catalog/data | PASS. pack add --sha256 1754 files, 328 assets (was 326); packs, scan (gen 1, 0 drift), search banner 42, search --files 567, show, resolve, doctor: all exit 0, text and --json |
| 3b | pack locate to v5 `KayKit Dungeon Pack 1.1` | PASS. exit 0, "64 files verified"; resolve exists:true x3 under the new root; doctor clean |
| 4a | cache deleted + `scan --rebuild` | PASS. generation 2, cache.sqlite3 recreated, `show --json` byte-identical to before (companions via:ref). Also OK when rebuilt on the drifted copy |
| 4b | doctor drift | PASS. VM-local copy, one file removed, one added: `problem drift ... 1 missing, 0 changed, 1 extra`, exit 4 (text and --json); clean copy exit 0 |
| 4c | pack add rerun | PASS. exit 5 "already added", suggests `pack locate`, `scan`, `pack update`; no deletion advice |
| 4d | .gitattributes | PASS. exists, `*.ndjson -text` / `*.yaml text eol=lf` |
| 4e | relative root | PASS. doctor exit 4 (roots_unreadable + no_root); resolve and packs exit 1 with "not an absolute path" |
| 5 | invariants | PASS. 0 catalog files contain /sessions, /home, /Users, drive letters or $HOME (files: pack.yaml, assets.ndjson, release manifest, .gitignore, .gitattributes, lock); 0 files newer than the marker in either Dungeon folder or at game-assets depth 2 |

## Defects reproduced
None against the acceptance rows.

## Plausible causes / observations
1. Oracle report lacks `sibling_capped_folders`; the cap's real-data effect cannot be read from it (likely GroupReport not copied into the oracle JSON).
2. Companion rows fell 95%: expected from the 64-per-folder cap; the oracle still matches OKF because ref-based edges are unchanged.
3. Asset count 326 -> 328 in Dungeon and 5448 -> 5666 overall is consistent with FE-1 L7/M2 (extension kept in standalone keys); not diffed per key.
4. Catalog working tree is left untracked/uncommitted after pack add (git status shows ?? files); `commitToRepo:false`, presumably by design.

## Not tested
sibling_capped_folders value on real data; Windows behaviour (rename retry, shared lock vs rebuild rename, junctions, OneDrive placeholders); GLB 64 MiB JSON cap on real data; read-error commit block on real data; SAVEPOINT per-pack failure; pack update; resolve --verify and tamper re-break; concurrent adds; 250k bench; MCP.

Evidence: ci.tail.log, oracle-report.json (trimmed), smoke-json.txt. Container target dir removed; VM files under $HOME/qa2 only (dcopy removed).
