# Work package: WP-S5 — Scan and search at collection size (Phase 0, spike S5)

Written by `asset-architect` (Opus 5.5) against `46d05aa`, frozen by the lead 2026-11-17. Lead changes: thresholds frozen as proposed; the 500k variant is optional (time budget); unit-level vs file-level default for MCP search is measured here and decided in the contracts step.

## Decision / uncertainty to retire
Does scan → manifest → SQLite hold at 250,000 files, and which search index is primary: (A) Iconarium's in-memory `Catalog`, or (B) SQLite FTS5 as a candidate prefilter with Iconarium's scorer ranking the candidates?
- **Proves A:** at 250k files A meets every threshold below and reproduces Iconarium's query semantics, so one code path suffices.
- **Proves B:** A misses cold open or memory, B meets every threshold, and B's hit counts equal A's or each difference is itemized.
- **Architect estimate (not evidence):** Iconarium's 50k set measured p95 ≤ 6.8 ms (filename/path), 18.8 ms (regex), 136 ms cold start. Linear ×5 → A ≈ 15–35 ms p95, ≈ 0.7 s cold open, 100–200 MB RSS. Cold open is the risk: `assetarium-cli search` is one-shot and loads the catalog each time.

## Baseline
- Assetarium `46d05aa`. Iconarium `0f051f3`: `svg-core/src/search/{query,ranking,catalog}.rs`, `iconarium-catalog/src/ops.rs`.
- Iconarium today: SQLite is the store; `load_catalog` feeds an in-memory `Catalog`, linear scan per query. Plain terms = `memchr` substring over a joined prefilter string; globs via `globset` (a `/` makes it a path glob); `re:` case-insensitive regex, 10 MiB size limit; `-term` excludes. Ranking: integer field weights (exact 1000 > filename word 60 > prefix 52 > substring 45 > path 30 …) minus a small depth penalty, ties by path rank. Folder and tag filters after search. Cursor `g<generation>:<offset>`; an old generation → `StaleCursor`.
- Inventory (June `asset-index`): 5 collections, 243,885 records, 2.76 GB — KayKit v5 27,809; Kenney 87,138; modern-exteriors 22,999; Modern_Interiors 52,970; moderninteriors-win 52,969 (near-copies; keep both as a realistic duplicate). Units from S4: KayKit 4,778, Kenney 46,840 records (`spikes/s4-rules/out/*.units.ndjson`), LimeZu exteriors 3,490 singles + 421 sheets.
- Container: 2 vCPU, 7 GB, rustc 1.97, `rusqlite` with `bundled`; record SQLite version (≥ 3.38 for trigram GLOB/LIKE). Never time anything on the VM mount (~12 ms per file, S1).

## Scope and non-goals
**Corpus.** (1) VM: `extract_corpus.py` greps `relative_path`, `size_bytes`, `format`, `category` and pack name from `asset-index/assets/*/packs/*.yaml` (315 files, 186 MB) in chunks ≤ 180 s → `out/corpus.tsv.gz`, staged into the container. (2) Pad to exactly 250,000 with 6,115 seeded synthetic records under `zz-synthetic/` (recombined real segments and names). (3) Unit key per record: KayKit and Kenney via S4's unit functions joined to S4's kind/category/facets; LimeZu exteriors via S4; both Modern Interiors copies via S1's crude collapse. (4) Report file and unit counts per collection. (5) 50k variant (subsample) to show the slope; 500k optional.

**Scan (container, local disk).** Tree with real names and depths, files empty or sparse (`set_len` to real size, no bytes). Full walk + stat (`std::fs::read_dir`; `jwalk` with 2 threads). Rescans: no change; 1% changed (2,500 files new size or mtime) — must detect exactly 2,500. NDJSON manifest write sorted by path. SQLite bulk insert (one transaction, prepared statement, WAL). Hashing: BLAKE3 over an in-RAM buffer of each record's real size, 1 and 2 threads.

**Projection.** `report.md` projects a Windows first scan and rescan: T = walk + N × open_cost + bytes / read_rate + bytes / (hash_rate × threads) + manifest + insert, tabulated for open_cost {0.05, 0.3, 1.0} ms and read_rate {0.5, 2} GB/s, 8 threads. Every assumed input labelled.

**Search.** Standalone bench crate `spikes/s5-scale/bench` (not the product workspace).
- A: port `query.rs`, `ranking.rs` and the scan/sort parts of `catalog.rs` (Eric's own code). Fields: name, stem, path, pack, tags, category.
- B: content table + FTS5. B1 `unicode61 remove_diacritics 2`, `prefix='2 3'` over a pre-split `words` column (split on `_ - . /`, camelCase, letter/digit). B2 trigram over name and path. Words and phrases → MATCH; exclusions → NOT; globs → trigram `GLOB` when ≥ 3 literal chars else full scan; `re:` and < 3-char terms → full scan with a Rust filter (`regexp()` user function or row iterator); facets → indexed columns joined on rowid. Ranking: Iconarium's scorer on candidate rows.
- Facets are filter parameters (plan §7); no `key:value` query syntax in this spike.

**Non-goals:** product crates, Tauri, thumbnails, real asset bytes in the container, NTFS claims.

## Ownership
- Lead: freezes, reviews, reruns the bench on the committed SHA, records the decision.
- `core-engineer`, serial, no worktree, owns `spikes/s5-scale/**` (`extract_corpus.py`, `bench/`, `queries.txt`, `README.md`, `report.md`). `out/` and `target/` gitignored. The path list stays in the container and `out/`; commit only the generator, `queries.txt` and summary statistics.

## Acceptance
Every search row at 250k files and at unit level; 3 warm-up + 20 timed runs; p50, p95, max. **Thresholds:** search p95 ≤ 50 ms and max ≤ 150 ms; `re:` and full-scan p95 ≤ 200 ms; cold open ≤ 1 s; RSS ≤ 300 MB; build ≤ 10 s.

| Requirement | Test / review | Exact evidence | Result |
|---|---|---|---|
| Corpus | Counts | 243,885 extracted (per collection = YAML `asset_count`) + 6,115 padding = 250,000; units per collection | not run |
| Full scan | Walk + stat | Wall time, files/s, `read_dir` and `jwalk` | not run |
| Rescan | No change; 1% changed | Time; exactly 0 and exactly 2,500 detected | not run |
| Persist | Manifest; SQLite insert | Time, MB, rows/s | not run |
| Hash cost | In-RAM BLAKE3 by real size | GB/s, total s, 1 and 2 threads | not run |
| Projection | Formula table | First scan and rescan for 250k on Windows, assumptions labelled | not run |
| Build and footprint | A, B1, B2 | Build time; RSS for A; DB size for B | not run |
| Cold open | New process to first page of a `pump`-class query | ms for A (load from SQLite) and B | not run |
| Latency | ~44 queries in `queries.txt` | p50/p95/max per class: word 5, two-word 4, phrase 3, exclusion 4, name glob 4, path glob 4, `re:` 4, short/prefix 3, Unicode/NFC 2, no-hit 2, facet-only 5, query + facet 4 | not run |
| Parity | A vs B per query | Equal `total` or each difference itemized (token vs substring); top-20 overlap | not run |
| Pagination | Page `tile`, limit 50 | Concatenated pages = full list, no duplicates; after a 1% update the next page → `StaleCursor` in A and B | not run |
| Determinism | Two runs | Identical ordered results | not run |
| Safety | `git status` | Changes only under `spikes/s5-scale/`; no path list, no asset bytes committed | not run |

**Decision rule:** (1) A meets every threshold → A primary, no FTS5 table. (2) A misses only cold open or RSS, B meets all → B primary. (3) B misses only the `re:`/full-scan class → still B, `re:` keeps its 200 ms threshold. (4) Neither passes → stop; lead chooses between unit-level-only MCP search and a long-running server.

**For the contracts step regardless:** SQLite tables `packs`, `releases`, `files(pack_id, rel_path, size, mtime_ns, blob, kind, unit_id)`, `assets(id, handle, kind, pack_id, category, status)`, `representations`, `companions`, `tags(asset_id, tag, source, confidence)`, `facets`, `meta(generation, schema_version)`; `search(query, filters, limit, cursor)` → `{total, hits, next_cursor}` with `StaleCursor`; query grammar frozen from Iconarium's `query.rs`; if B wins add `assets_fts` and `files_fts`.

## Execution
1. VM: `python3 spikes/s5-scale/extract_corpus.py <asset-index> spikes/s5-scale/out/corpus.tsv.gz`; stage it into the container.
2. Container (build in /tmp; outputs mount is noexec): `cargo run --release -- gen|scan|hash|build|query|page --corpus <corpus> --n 250000`.
3. RSS via `/usr/bin/time -v`. Drop page cache before cold runs if permitted, else label runs warm.
4. The bench's `walk` subcommand stays cross-platform and read-only so Eric can later run `walk <root>` and `walk --hash <root>` on Windows.

**Measured on Windows later, not here:** NTFS enumeration rate, Defender per-open and read cost, cold-cache read rate, long paths, fsync in `%LOCALAPPDATA%`, core count.

## Stops
Extracted count ≠ 243,885 or a collection ≠ its `asset_count`; container cannot create 250k files (then run at 50k, extrapolate, label it); crates.io unreachable; total bench time > 30 min; about 3 hours of engineer time; two failed repairs without new evidence; any asset bytes in the container, any write outside `spikes/s5-scale/`, any push.

## Handoff
`report.md` with every row and the decision under the rule; rows passed / failed / not run. Lead records the primary index and frozen table list for plan §4 and §7.
