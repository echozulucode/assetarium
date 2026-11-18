# Phase 3 evidence

| File | What | Commit | Where it ran |
|---|---|---|---|
| `wp-30/` | Interface freeze: work packages WP-31 and WP-32, lead changes, open questions | `efe5747` | Architect, read-only |
| `fe-3-review.md` | Fresh-eyes review of Phase 3 (0 Critical, 1 High, 3 Medium, 6 Low) with rulings | `8ef6951` | Read-only review |
| `qa-3/` | QA-3 acceptance: `just ci` (412 tests), both replays exact, the production route on the VM with real KayKit folders (listing + `--refs-from`, then `pack update` from the v6.1 folder: §18.10 exactly), gate, tampering, revival, projects impact, catalog untouched while staging; defects D1-D9 | `8ef6951` | Container and Eric's machine, Linux VM, packs read-only |
| `qa-3b/` | QA-3b re-verification after WP-33: `just ci-core` (472 tests) and both replays exact; M2, M3, L1, L4, L6, D1–D8 pass; defects D10 (a resumed hash stage re-stats the whole saved walk before any deadline check, so on the slow VM mount a round overshoots the budget and the real v6.1 update could not finish in 180 s calls), D11 (a same-size, mtime-restored content change is invisible to the stat-keyed cache, by design), D12 (progress label) | `89dd951` | Container and VM |
