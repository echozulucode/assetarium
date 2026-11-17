# S5 report: scan and search at collection size

Engineer: `core-engineer`. Baseline: Assetarium `46d05aa`, Iconarium `0f051f3`. Container: 2 vCPU, 7 GB, rustc 1.97, SQLite 3.53.2 (bundled, >= 3.38 for trigram). All timings are Linux container, local disk, **warm page cache** (dropping caches is not permitted). Sample counts: 3 warm-up + 20 timed runs per query; class figures pool every sample of the class (word 100 samples, etc.). Run-to-run noise on this shared container is real: one four-engine run showed A about 2x slower across the whole files level (cause unknown; a cargo test ran at its start); that run was discarded and the files level rerun idle. The idle numbers reproduced the first run within about 10 percent.

## Decision (WP rule)
**Rule 1: engine A is primary; no FTS5 table.** A meets cold open, RSS and build with wide margin and every p95/max threshold except one reading: plain A's path-glob class is p95 65.9 ms / max 68.3 ms at 250k files (66-75 ms across four runs), over the 50 ms "search" line but under the 200 ms "full-scan" line. Path globs are a per-entry regex over every path, so I count them as full-scan and A passes as ported. If the lead reads path-glob as a 50 ms class, the one-function change in `ranking.rs` (engine `a2`: require the glob's longest literal before running the regex) brings it to 22.4 / 29.0 ms with identical results in 45/45 queries at both levels. Recommendation: adopt `a2`.
B fails more than the `re:` class (rule 3 does not apply): B1 and B2 both miss p95 <= 200 ms on `re:`, Unicode, and (B1) glob classes, because their fallback is a full row scan at 190-340 ms. B2 is the only B with exact A parity, B1 loses mid-word matches.

## Acceptance
| Requirement | Result | Evidence |
|---|---|---|
| Corpus | **pass** | 243,885 extracted = 5 collections, each equal to its pack YAML `asset_count` sum (KayKit 27,809; Kenney 87,138; modern-exteriors 22,999; Modern_Interiors 52,970; moderninteriors-win 52,969; all 315 pack files agree) + 6,115 seeded synthetic = 250,000. Units: KayKit 4,778, Kenney 46,840, LimeZu exteriors 3,911 (3,490 singles + 421 sheets), Modern Interiors 52,965 and 52,964 (S1 crude collapse: almost no collapse, PNG singles), synthetic 6,114; **167,572 units**. Bytes 2.833 GB. `out/corpus-stats.json` |
| Full scan | **pass** | 250,000 files, 2.83 GB apparent (sparse). `read_dir`: 490 ms best of 3 = 510,571 files/s (523/497/490). `jwalk` 2 threads: 553 ms = 452,284 files/s (615/617/553). Linux warm only |
| Rescan | **pass** | no change: 0 added, 0 removed, 0 changed, 671 ms best (walk + manifest load + diff). 1% (2,500 files: 1,250 size, 1,250 mtime-only): detected exactly 2,500 changed, 0 added, 0 removed, 664 ms |
| Persist | **pass** | NDJSON manifest 38.7 MB, 88 ms; sort 66 ms. SQLite (one txn, prepared, WAL, unique index) 775 ms = 322,654 rows/s, 59.3 MB |
| Hash cost | **pass (optimistic)** | BLAKE3 in RAM, real sizes: 1 thread 0.53 s = 5.37 GB/s; 2 threads 0.31 s = 9.18 GB/s (efficiency 0.85). Cache-warm reused buffer, no open or disk: an upper bound |
| Projection | **pass** | below; assumed inputs labelled |
| Build and footprint | **pass** | cargo cold build 66.8 s, incremental 7-8 s. Index build: A = load from SQLite 251 ms + path order 48 ms = **299 ms**; B1 2.94 s (base insert 0.45 + indexes 0.17 + FTS 2.28); B2 4.96 s (0.45 + 0.19 + 4.28). All <= 10 s. DB size: base (A's source) 34.6 MB; B1 84.3 MB; B2 142.3 MB. Unit level (167,572): A 250 ms; B1 1.68 s; B2 2.45 s; 23.9 / 54.5 / 88.6 MB. **RSS of A: 151.2 MB (files), 101.5 MB (units)**, peak of a fresh process (limit 300). B process ~7 MB (page cache not counted) |
| Cold open | **pass** | new process to first page of `pump`, 7 runs, warm cache: A files wall 408 ms median (max 425): sqlite read + entry build 309, order 50, first page 14.5. A units 266 ms. B1 and B2: 2.9 ms wall (open 0.5 ms, query 0.7 ms) at both levels. Limit 1 s |
| Latency | **pass with the path-glob note** | table below; `out/latency-summary.*.csv`, per query `out/latency.*.json` |
| Parity | **pass for B2, itemized for B1** | below |
| Pagination | **pass** | `tile`, limit 50: files 541 pages (A, B2, 27,012 hits), 538 (B1, 26,871); concatenation = full list, 0 duplicates, in A, B1, B2, both levels. After a 1% update (2,500 rows, generation +1) the old cursor returns `StaleCursor` in all three (B also on the same connection); a fresh query works |
| Determinism | **pass** | two separate runs, 4 engines x 45 queries x 2 levels, digests (total + ordered ids + scores) byte-identical (`cmp`) |
| Safety | **pending lead check** | all writes under `spikes/s5-scale/`; corpus, tree, DBs, build outputs stayed in the container; asset-index and game-assets read only; no asset bytes; committed files carry no path list (parity JSON stripped of sample paths) |

45 queries (WP said about 44): word 5, two-word 4, phrase 3, exclusion 4, name glob 4, path glob 4, `re:` 4, short/prefix 3, Unicode 3 (`1×1`, `ù` NFC, `u`+U+0300 NFD), no-hit 2, facet-only 5, query+facet 4. Facet-only and query+facet use `pack`, `kind`, `category` filter parameters; kind is the file format at file level and the S4 kind at unit level.

## Latency at 250,000 files (p50 / p95 / max ms). Thresholds: p95 <= 50, max <= 150; `re:`/full-scan p95 <= 200
| class | A | a2 (A + glob prefilter) | B1 | B2 |
|---|---|---|---|---|
| word | 6.7 / 7.3 / 7.7 | 6.9 / 7.5 / 8.5 | 0.3 / 0.6 / 0.6 | 0.4 / 0.7 / 0.8 |
| two-word | 7.4 / 11.7 / 23.4 | 7.3 / 11.6 / 15.2 | 0.4 / 0.8 / 0.9 | 0.9 / 1.1 / 1.3 |
| phrase | 5.7 / 8.7 / 9.1 | 6.8 / 12.5 / 13.4 | 1.0 / **75.0** / 97.9 | 1.2 / **81.4** / 88.2 |
| exclusion | 7.3 / 8.5 / 8.7 | 7.5 / 8.5 / 13.2 | 3.7 / 30.4 / 43.1 | 3.2 / 28.3 / 39.4 |
| name glob | 17.5 / 21.0 / 22.4 | 7.1 / 8.6 / 11.4 | 252 / **292** / 331 | 3.6 / 7.0 / 7.1 |
| path glob | 60.4 / **65.9** / 68.3 | 12.3 / 22.4 / 29.0 | 293 / **343** / 413 | 31.4 / **103.9** / 112.2 |
| `re:` | 19.0 / 39.9 / 58.4 | 17.5 / 41.6 / 44.2 | 261 / **334** / 345 | 259 / **317** / 360 |
| short/prefix | 6.5 / 7.8 / 8.9 | 6.6 / 8.9 / 10.6 | 1.8 / 14.8 / 15.0 | 230 / **287** / 315 |
| Unicode | 6.8 / 10.1 / 10.6 | 6.8 / 11.1 / 11.4 | 223 / **277** / 295 | 248 / **293** / 316 |
| no-hit | 6.8 / 7.4 / 7.4 | 6.8 / 10.4 / 12.9 | 0.1 / 0.1 / 0.2 | 0.2 / 0.2 / 0.3 |
| facet-only | 1.0 / 1.3 / 2.0 | 0.9 / 1.2 / 1.4 | 0.1 / 0.7 / 1.0 | 0.0 / 0.7 / 1.2 |
| query + facet | 2.0 / 10.1 / 10.5 | 2.0 / 6.6 / 10.4 | 2.8 / 22.8 / 24.6 | 2.6 / 19.5 / 22.2 |

Bold = over its threshold (B1 glob and B2 `re:`/short/Unicode are full-scan classes, so 200 applies to them; phrase and B2 path glob are over 50 only when read strictly; B1 and B2 name/path glob, `re:`, short and Unicode classes are over 200 where marked >= 277). Strictly, plain A's only miss is path glob 65.9 > 50.

## Latency at unit level (167,572 units; p50 / p95 / max ms)
| class | A | a2 | B1 | B2 |
|---|---|---|---|---|
| word | 4.5 / 4.9 / 5.0 | 4.5 / 4.8 / 5.0 | 0.1 / 0.4 / 0.4 | 0.3 / 0.5 / 0.5 |
| two-word | 4.8 / 5.0 / 5.2 | 4.5 / 4.9 / 14.8 | 0.3 / 0.5 / 0.5 | 0.8 / 1.2 / 1.4 |
| phrase | 4.8 / 6.2 / 7.1 | 4.7 / 6.6 / 6.8 | 0.5 / 61.6 / 69.7 | 0.7 / 106 / 130 |
| exclusion | 5.0 / 6.0 / 6.8 | 4.9 / 6.1 / 8.5 | 2.0 / 24.9 / 26.2 | 1.8 / 25.4 / 26.5 |
| name glob | 10.5 / 13.4 / 15.6 | 4.7 / 5.7 / 6.2 | 162 / 207 / 241 | 1.3 / 4.1 / 5.1 |
| path glob | 35.0 / 47.9 / 48.8 | 5.4 / 12.2 / 12.9 | 192 / 214 / 273 | 6.9 / 61.3 / 66.1 |
| `re:` | 10.7 / 19.9 / 20.0 | 10.5 / 20.2 / 20.7 | 175 / 206 / 246 | 183 / 230 / 246 |
| short/prefix | 5.1 / 7.4 / 14.9 | 4.7 / 5.5 / 5.5 | 1.5 / 12.5 / 12.9 | 162 / 199 / 209 |
| Unicode | 3.7 / 3.8 / 4.5 | 3.7 / 5.8 / 6.6 | 135 / 198 / 202 | 163 / 190 / 197 |
| no-hit | 4.4 / 8.9 / 9.4 | 4.5 / 4.7 / 4.7 | 0.1 / 0.2 / 0.2 | 0.1 / 0.2 / 0.2 |
| facet-only | 0.7 / 0.8 / 0.9 | 0.7 / 0.7 / 1.3 | 0.1 / 0.2 / 0.3 | 0.1 / 0.2 / 0.3 |
| query + facet | 0.9 / 1.5 / 1.5 | 0.9 / 1.4 / 1.5 | 1.4 / 18.4 / 20.3 | 1.2 / 27.5 / 28.2 |

A at unit level passes every threshold as ported (path glob 47.9 p95, just under 50). Unit-level search is 25-40 percent cheaper than file-level in A (smaller catalog) but the corpus here is not unit-dominated: Modern Interiors collapse to almost nothing under the crude rule. File-level vs unit-level default is a contracts decision; neither level is a latency problem for A.

## Slope: 50,000-file variant (subsample, 33,514 units)
Scan: `read_dir` 89 ms (562k files/s), `jwalk` 115 ms, rescans detect exactly 0 and 500, SQLite insert 107 ms, hash 5.29 / 9.23 GB/s. A load 73 ms + order 8 ms; cold open wall 79 ms median; A RSS about 35 MB; B1 index 474 ms, B2 726 ms. Search p95 (files, A): word 1.5, path glob 12.8, `re:` 14.1; B1 `re:` 72, B2 `re:` 73. Everything scales close to linearly with N from 50k to 250k (A scan 4.8-5x, cold open 5x, RSS 4.3x). `out/50k/`. The 500k variant was not run (optional, time budget).

## Parity (A as reference, 45 queries per level)
- **B2 (trigram): totals equal in 45/45 at both levels; top-20 order identical in 45/45.** `a2` likewise 45/45 and 45/45.
- **B1 (words): equal totals in 34/45 (files) and 35/45 (units); in every difference B1 is a strict subset of A (0 hits only in B1).** Cause in all of them: FTS5 matches word prefixes, Iconarium matches substrings anywhere. Itemized at file level (A -> B1): `sword` 271 -> 269 (`longsword`), `kitchen table` 67 -> 0 (`kitchentable_A.fbx`, one word), `hospital bed` 16 -> 15 (`flatbed`), `door -wood` 2291 -> 2242 (`indoor`, `trapdoor`), `tile -shadow` 26,740 -> 26,600 (`Textiles`), `tree -png -mtl` 2276 -> 2254 (`streetlight`), `pu` 9468 -> 1898 (`computer`, `cpu`), `ch` 28,455 -> 12,953 (`Touch`, `bench`), `ump` 940 -> 0 (`jump`, `pumpkin`, `Stump`), `tile`+category 22,488 -> 22,463, `tree`+category 1892 -> 1879. Unit level adds `door`+kind 157 -> 155 and has the same shape. Top-20 overlap is 1.0 except `kitchen table` and `ump` (0.0) and `hospital bed` (0.94).
- Unicode: `ù` NFC finds 2 files in all engines; `1×1` finds 3 in all engines; the NFD form `u`+U+0300 finds 0 in all engines (Iconarium does not normalize; unicode61 `remove_diacritics` did not rescue it because my word splitter breaks on the combining mark). The product must NFC-normalize the query.

## Windows projection (first scan and rescan, 250,000 files, 2.833 GB)
Formula: `T = walk + N x open_cost + B/read_rate + B/(hash_rate x threads) + manifest + insert`. Measured inputs: walk 0.49 s, manifest 0.09 s, SQLite insert 0.77 s, no-change rescan 0.67 s, hash 5.37 GB/s/thread. **Assumed:** open_cost in {0.05, 0.3, 1.0} ms; read_rate in {0.5, 2} GB/s; 8 threads with the 2-thread efficiency 0.85 carried to 8 threads (36.7 GB/s total, container has 2 vCPU so untested); Linux warm walk used as the Windows walk term (NTFS not measured). The WP formula keeps opens serial; the last column spreads opens over 8 threads (also assumed).

| open_cost ms | read_rate GB/s | first scan, serial opens (s) | first scan, opens / 8 threads (s) |
|---|---|---|---|
| 0.05 | 0.5 | 20 | 9 |
| 0.05 | 2 | 15 | 4 |
| 0.3 | 0.5 | 82 | 16 |
| 0.3 | 2 | 78 | 12 |
| 1.0 | 0.5 | 257 | 38 |
| 1.0 | 2 | 253 | 34 |

Rescan with 1% changed (stat walk plus open, read and hash of 2,500 files): 0.8-1.5 s at open_cost <= 0.3 ms, 3.2 s serial / 1.0 s parallel at 1 ms. The open-per-file term dominates first scans: with Defender-like 0.3-1.0 ms opens a serial first scan is 1.5-4 minutes, so hashing must run on several threads and rescans must stay stat-only (no-change rescan = walk only). Windows numbers to measure later with `walk` and `walk --hash` on Eric's machine: NTFS enumeration, Defender per-open and read cost, cold read rate, long paths, fsync in `%LOCALAPPDATA%`, core count. For reference only, `walk --hash` over the sparse tree here (reads zeros, no disk) ran 2.1 s for 250,000 files on 2 threads (1.35 GB/s).

## For the contracts step
- Engine A, loaded from SQLite on open (0.3 s at 250k, 150 MB). No `assets_fts` / `files_fts`. For a long-lived MCP server load once; for one-shot CLI 0.4 s per invocation is acceptable at 250k.
- Take `a2` glob prefilter. Freeze query grammar from `query.rs` as ported (verbatim, 3 tests pass); add NFC normalization of the query.
- `search(query, filters, limit, cursor)` -> `{total, hits, next_cursor}` worked as specified: cursor `g<generation>:<offset>`, `StaleCursor` on generation mismatch, ties broken by path rank (rowid = path-order rank), total computed by the scan. Stable ids: here id = path rank, which changes when a path is inserted; the product's minted asset ids must not be used as ranks.
- `meta(generation, schema_version)` is what makes StaleCursor work; the bench bumps generation on any content update.
- Frozen table list unchanged (`files(pack_id, rel_path, size, mtime_ns, blob, kind, unit_id)` etc.); the bench's own `files` table is a flat search table, not that contract.

## Limits of this evidence
- Warm page cache only; true cold-disk open is unmeasured. The tree is sparse, so open/read/hash are not representative of disk or Defender.
- File-level tags are empty (the asset-index tags are path tokens); unit-level tags are S4 tokens plus facet values. A real tag-heavy catalog would grow A's RSS and scan time.
- Unit-to-file mapping (`files.unit_id`) was not built: the unit catalog is S4's unit records directly (KayKit and Kenney members are not joined back to files); Modern Interiors uses S1's crude collapse.
- Search ran single-threaded. One 2-vCPU shared container, run-to-run spread up to ~10 percent, one 2x-slow run discarded and disclosed above.
- Total bench time about 25 minutes (estimate from wall times, not instrumented), under the 30-minute stop.
