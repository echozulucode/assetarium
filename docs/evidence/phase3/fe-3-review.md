# FE-3: fresh-eyes review of Phase 3 at 8ef6951

Reviewer: `fresh-eyes-reviewer` (emulated, Opus), read-only, 2026-11-17. Recorded by the lead from the hand-back; line numbers refer to `8ef6951`. No Critical findings: ID uniqueness and retention (`taken[]`, fatal assertions, `check_transition`, re-check of minted IDs and handles against other packs at apply) look sound. Fixes go to WP-33.

| ID | Severity | Finding | Ruling (WP-33) |
|---|---|---|---|
| H1 | High | A resumed hash run trusts the saved walk's stat (`update/stage.rs` 924, 943, 1068): a folder changed between an incomplete run and its resume keeps stale hashes and misses new files; the `RefsOnly` path stores refs parsed from current bytes under the cached hash, poisoning the content-keyed refs table. The walk never expires | Re-stat every walk entry before a cache lookup and key on the current stat; a stat change re-hashes. Walk header carries pack, version, source path and creation time; a mismatch discards the walk; the walk is deleted on any exit other than 6. Refs are stored only under a hash computed from the bytes just parsed. Test: modify a file between an incomplete run and its resume with size and mtime restored |
| M1 | Medium | Cache key (path, size, mtime) has no racily-clean guard; `mtime_ns` falls back to 0; re-extracted zips keep equal stat | Never reuse an entry with `m = 0` or with mtime ≥ (cache write time − 2 s); add the file ID (inode / NTFS file index) when available |
| M2 | Medium | Stage and apply hash staged files, then read them again; nothing checks the staged ledger against the staged manifest | Read staged bytes once and digest the in-memory bytes in both stage and apply; at apply, every active ledger rep and companion `p`/`h` must be in the staged manifest with the same hash (else `Invalid`) |
| M3 | Medium | A pending manifest from a crash can later look committed (`stage.rs` 1348, 1276; `ledger/write.rs` 332) | Staging refuses (or seqs past) a pending manifest of another version; `commit_release` checks the existing file's header seq |
| L1 | Low | `staging/`, `hashcache/`, `projects.toml` derived from `--index`/`--roots` can land inside the catalog | Refuse as `refuse_catalog_in_roots` does |
| L2 | Low | Revival lookup is quadratic (`reconcile.rs` 855-897) | HashMaps by (subpack, key) and by digest |
| L3 | Low | Refs cached by content alone, though `refs::extract` dispatches on extension | Key by (hash, extension class) |
| L4 | Low | Listings skip only paths under `.git/`; the scanner skips folders containing a nested `.git`. `bytes` sum overflows on hostile sizes | Mirror the nested-repo rule; `checked_add` → `Invalid` |
| L5 | Low | `--relink` trusts `report.source.path` | Sample check like `pack locate` before `set_root` |
| L6 | Low | `ReleaseVersion` accepts a trailing `.` (collides on Windows) | Reject trailing `.`/space and device names |

Done well: gate recomputed at apply; `finish_staging` refuses `Conflict` if the previous ledger or `pack.yaml` changed during hashing; bounded listing reader with line numbers; integer-exact Jaccard with content-then-structure rounds; key-twin handling with a randomized property test.

Not reviewed: `group.rs`, `index::sync` internals, replay numbers (not run), test coverage depth, exit-code mapping, MCP, Windows behaviour.
