# QA-1: Phase 1 at 34bbfed51ccf40715d81df8649c5a608324f4222

HEAD in /work/wt/qa-1 equals the assigned commit. No tracked file changed.

| # | Check | Result |
|---|---|---|
| 1 | `just ci` (container, debug) | PASS. exit 0, 211 tests passed, 0 failed, 0 ignored, fmt and clippy -D warnings clean, ~3 min (ci.tail.log) |
| 2 | `oracle_kaykit` fresh state | PASS. status match, exit 0 on first run, 45.5 s. Model assets 4778/4778/OKF 4778; file_refs 18219/18219 (gltf buffers 4324, images 4437, mtllib 4659, map_ 4799); unresolved 0; keys missing/extra 0; formats mismatches 0; key and format collisions 0; casefold differences 0; read errors 0; files 28210 (+10 .url ignored); via_sibling companion rows 49224 over 364 files (oracle-report.json) |
| 3 | Real-data smoke, Dungeon 1.1 | PASS with deviation (below). pack add --sha256: 1754 files, 326 assets, 18.6 s. packs, scan, search banner (42), search --files (567), show, resolve, doctor all exit 0 in text and --json |
| 3b | Moved-root | PASS with deviation. `KayKit Dungeon Remastered 1.1` does NOT exist. Substituted (a) v5 `KayKit Dungeon Pack 1.1` (1754 files) and (b) a VM-local renamed copy `Dungeon Remastered (old) 1.1` (spaces, parentheses). Both: locate exit 0 "64 files verified", resolve returns the new root with exists:true, `scan --verify` 0 missing/0 changed. Unrelated folder: exit 5 denied, 64 of 64 sampled mismatch |
| 4 | Invariants | PASS. 0 catalog files match /sessions/, /home, /Users/, drive-letter, or $HOME. Absolute paths appear only in roots.toml and CLI output. 0 files newer than the marker in either Dungeon folder or at game-assets depth 2. Catalog hash set unchanged after locate/resolve |
| 5 | Break attempts | PASS for 10 of 10, with observations below |

## Break attempts
- pack add twice: exit 5 "denied ... use pack update"; catalog bytes unchanged.
- --catalog inside the pack folder (VM-local copy only, to protect game-assets): exit 5 refused, directory not created.
- Cursor: valid next page OK; garbage cursor exit 2 malformed; cursor reused with another query exit 2 "belongs to another search"; after `scan --rebuild` (generation 2) the old cursor exit 5 "results changed"; full walk of 326 assets in pages of 10 gives 326 unique.
- resolve unknown ID: exit 3. Malformed ID, empty, handle with `;`, spaces, `../..`: exit 2, nothing executed. Invalid UTF-8 argument: exit 2 (clap).
- Search with quotes, `*`, `()`, `OR 1=1`: no crash, exit 3 with empty hits.
- Tamper on the local copy: same-size byte flip is not seen by the stat scan (exit 0), seen by `scan --verify` and `resolve --verify` (exit 4). Deleted file plus extra file: stat scan exit 4 listing both.
- Concurrent pack add of two different packs: both exit 0, 978 asset IDs, 0 duplicates, scan clean.
- Concurrent add of the same pack id: one exit 0, one exit 5 (denied). No lock-timeout message was observed, so lock contention itself is untested.
- Pack folders with spaces and parentheses: pack add, locate and resolve work; `--ignore "*.png"` ignored 1 file.

## Observations (not defects against the acceptance rows)
1. The task's moved-root folder name does not exist in the mount; the test was run on substitutes.
2. `doctor` printed "no problems" while a pack file was missing (it appears not to check drift). `scan` does.
3. Stat-mode scan misses a same-size content change even though mtime changed; documented as "stat only".
4. A cursor is accepted with a different `--limit` than it was issued with; the page start moves with it.
5. `doctor` reports `root_shared` when two packs point at one root (my test setup), as designed.

Not run: Windows rename retry, long paths, 250k bench, kill-mid-commit crash test on real data, MCP (Phase 2), fixture moved-root test in ci beyond its passing.
