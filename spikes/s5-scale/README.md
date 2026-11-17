# S5 scale spike: scan, persist and search at 250,000 files

Frozen plan: `work-package.md`. Results: `report.md`. Summary data: `out/` (force-add; the root `.gitignore` ignores `spikes/**/out/`).
Nothing here touches asset bytes: the benchmark tree is sparse/empty files made from paths and sizes only.

## Reproduce (container or any Linux box with Rust >= 1.97 and crates.io)

```sh
# 1. where the asset-index lives (read only). Writes out/corpus.tsv.gz (gitignored, never commit).
python3 -I extract_corpus.py <asset-index-dir> out/corpus.tsv.gz        # stops unless 243,885 rows and pack counts match

# 2. build on local disk (the mounted outputs/VM folders are slow or noexec)
export CARGO_TARGET_DIR=<scratch>/target
cargo build --release --manifest-path bench/Cargo.toml
B=$CARGO_TARGET_DIR/release/s5-bench

# 3. data + sparse tree (pads to exactly 250,000; --n 50000 gives the subsample variant)
$B gen --corpus out/corpus.tsv.gz --s4-units <s4-rules/out> --data <scratch>/data --n 250000 --make-tree <scratch>/tree --stats-out out/corpus-stats.json
$B scan  --root <scratch>/tree --data <scratch>/data --out out      # walk (read_dir, jwalk x2), manifest, SQLite, rescans
$B hash  --data <scratch>/data --out out                            # in-RAM BLAKE3, 1 and 2 threads
for L in files units; do $B build --level $L --data <scratch>/data --out out; done
$B project --out out                                                # Windows projection table -> out/projection.md

# 4. search (3 warm-up + 20 timed runs per query; engines a, a2, b1, b2)
for L in files units; do $B query --level $L --queries queries.txt --engines a,a2,b1,b2 --tag run1 --data <scratch>/data --out out; done
$B query --level files --queries queries.txt --engines a,a2,b1,b2 --tag run2 --no-timing ...   # determinism: cmp the two digests files
$B page  --level files --data <scratch>/data --out out              # pagination + StaleCursor after a 1% update
python3 -I bench/scripts/cold.py $B <scratch>/data files a 7        # cold open (new process per run; page cache stays warm)
```

`walk <root> [--hash] [--jwalk] [--threads N]` is std-only, read-only and cross-platform; run it on Windows later.

## Engines
- `a`: Iconarium's in-memory `Catalog` (query.rs, ranking.rs, catalog.rs ported from Iconarium 0f051f3), loaded from SQLite.
- `a2`: `a` plus a glob literal prefilter (`ranking.rs`, marked ASSETARIUM ADDITION). Identical results.
- `b1`: SQLite FTS5 unicode61 word index (pre-split words, prefix 2 and 3) as candidate prefilter, Iconarium scorer on candidates.
- `b2`: SQLite FTS5 trigram index (path, pack/category/tags), same scorer.

`queries.txt`: `class<TAB>query<TAB>file-level facets<TAB>unit-level facets`; facets are filter parameters (`pack=`, `category=`, `kind=`), not query syntax.
