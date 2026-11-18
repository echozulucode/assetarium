# Phase 1 evidence

| File | What | Commit | Where it ran |
|---|---|---|---|
| `oracle-kaykit-wp13-8852778.json` | `oracle_kaykit` example (WP-13) against the real KayKit v6.1 folder and the OKF repo, file list from the S1 manifest; status `match` | `main` after merging WP-13 (`8852778`), static Linux build | Eric's machine, Linux VM over the folder mount, read-only; 97.7 s, one run |

QA-1 reruns the oracle at the Phase 1 merge SHA and adds its own evidence here.
| `qa-1/` | QA-1 at `34bbfed`: ci (211 tests), oracle match, Dungeon pack smoke, moved root, break attempts | `34bbfed` | container + Eric's machine (VM), read-only on assets |
| `qa-1b/` | QA-1b at `c1585ee` after the FE-1 fixes: ci (238 tests), oracle match, smoke, cache rebuild, drift, re-add message, relative root refused | `c1585ee` | container + Eric's machine (VM), read-only on assets |
