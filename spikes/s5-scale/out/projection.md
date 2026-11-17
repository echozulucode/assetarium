Inputs (measured in the Linux container unless marked ASSUMED):

- N = 250000 files, B = 2.833 GB
- walk+stat (warm, Linux read_dir) = 0.49 s -- Windows NTFS walk NOT measured; used as the walk term
- manifest write = 0.09 s, SQLite insert = 0.77 s, no-change rescan (walk+manifest load+diff) = 0.67 s
- BLAKE3 in RAM: 5.37 GB/s/thread (1T), 2T efficiency 0.85; ASSUMED the same efficiency at 8 threads -> 36.72 GB/s total
- ASSUMED: open_cost per file in {0.05, 0.3, 1.0} ms (0.3-1.0 = Defender-like), read_rate in {0.5, 2} GB/s, 8 threads, opens serial (WP formula) or spread over 8 threads (parallel column)

First scan: T = walk + N*open_cost + B/read_rate + B/hash_rate + manifest + insert

| open_cost ms | read_rate GB/s | T serial opens (s) | T opens/8 threads (s) |
|---|---|---|---|
| 0.05 | 0.5 | 20 | 9 |
| 0.05 | 2 | 15 | 4 |
| 0.3 | 0.5 | 82 | 16 |
| 0.3 | 2 | 78 | 12 |
| 1 | 0.5 | 257 | 38 |
| 1 | 2 | 253 | 34 |

Rescan with 1% changed: T = no-change rescan + 1% x (open + read + hash) + 1% insert

| open_cost ms | read_rate GB/s | T serial (s) | T /8 threads (s) |
|---|---|---|---|
| 0.05 | 0.5 | 0.9 | 0.8 |
| 0.05 | 2 | 0.8 | 0.7 |
| 0.3 | 0.5 | 1.5 | 0.8 |
| 0.3 | 2 | 1.4 | 0.8 |
| 1 | 0.5 | 3.2 | 1.0 |
| 1 | 2 | 3.2 | 1.0 |

No-change rescan (stat only, no opens): 0.7 s Linux-measured; Windows walk term is a lower bound.
