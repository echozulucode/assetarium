# QA-3: Phase 3 (pack update) acceptance at 8ef6951b366968d621d1beb2f40b2d84872fbbdc

HEAD verified: `git -C /work/wt/qa-3 rev-parse HEAD` = 8ef6951b366968d621d1beb2f40b2d84872fbbdc. No tracked file changed; evidence only under this folder.

| # | Check | Result | Evidence |
|---|---|---|---|
| 1 | `just ci` | PASS | just-ci.log: fmt, clippy -D warnings, tests; 412 passed, 0 failed, 0 ignored (43 test binaries); EXIT=0 |
| 2 | `replay-s1-core`, `replay-s1` | PASS | both exit 0; core 56 checks pass, catalog replay 36 checks pass, failed 0. Numbers: files 25102/2678/1/6/423/14, assets 4854/638/6/168/14/0, 63 new models, reclassify 174, ledger 5680 (5666+14), diff assets {168,6,14,5492}, second apply StaleReport prev_ledger |
| 3 | Real end-to-end on the VM | PASS for the listing route; NOT POSSIBLE as worded (see D1, D9) | transcript.txt. Real-folder v6.1 report equals §18.10 exactly, no difference to explain. 2 resume rounds for add, 2 for update |
| 4a | gate | PASS | syn pack 45 of 200 (22.5%) -> blocking tombstone_gate; apply rc=5 until `--accept-tombstones syn-pack` |
| 4b | edited report | PASS for gate and inputs; counts are not checked (D5) | blocking item removed + counts zeroed -> rc=5; inputs hash changed -> rc=5 stale; staged ledger/manifest bytes touched -> rc=5 stale |
| 4c | second apply | PASS | rc=5 "stale: prev_ledger changed" (update, regroup, KayKit) |
| 4d | rename/change/add/revive | PASS | rename -> moved_blob_only, asset moved, ID kept; same-path byte change -> changed, ID kept; add -> new ID; remove (accepted) then restore -> revived with old ID (by key, and by hash under a new name) |
| 5 | `pack regroup`, unchanged rules | PASS with note D6 | all unchanged, 0 tombstoned/new; manifest bytes identical; ledger body identical; only ledger header `prev`/`created` rewritten on apply |
| 6 | Projects impact | PASS | impact lists the changed locked asset; add idempotent; list/remove ok; missing project -> project_unreadable; projects.toml only in data folder; 0 catalog files contain an absolute path |
| 7 | Catalog untouched while staging | PASS | sha256 of every catalog file identical before/after staging on KayKit (re-stage), dp and regroup |
| 8 | stdout/stderr, exit codes | PASS with notes D3, D4, D8 | 0,2,3,4,5,6 all observed as documented; --json stdout is one JSON line every time; stderr empty in every success path |
| 9 | Break it | PASS with D2, D3, D7 | hostile listings, escapes, refs-from other pack, apply after folder changed, SIGINT mid-hash then resume (correct result), see transcript.txt |

## Defects (reproduced)
- D1 (Medium on the VM, none on Windows): `pack add --from DIR` has no `--budget-secs`/resume. Repro: `pack add kaykit-complete --from "<mount>/The Complete KayKit Collection v5" ...` under `timeout 160` exits 124, nothing written; with `--budget-secs` clap rejects it (rc=2). On the mount the full hash needs about 6 min against the 180 s shell cap. §18.6 only promises resume for `pack update --from` and `--refs-from`, so this is a gap against the QA brief, not against the contract. Cause: ingest of a folder uses the non-resumable scan.
- D2 (Low-Medium): `--budget-secs` is not honoured during the walk. `pack update ... --rescan --budget-secs 3` ran 89.9 s and exited 0 (cache was complete). §18.6 says walk included. Risk: a slower mount overshoots the 180 s cap in the walk stage. Cause: `walk_tree` has no deadline check.
- D3 (Low): `pack add --from DIR --refs-from X` silently ignores `--refs-from` (rc=0). Cause: no clap conflict.
- D4 (Low): inconsistent exit codes for bad input: malformed listing lines, malformed report and missing report file exit 1 (the last prints no path: "No such file or directory (os error 2)"); "listing has no indexable files" and unknown pack in report exit 2.
- D5 (Info, by design §18.7): editing counts in report.json does not stop `--apply` (applied with files.new=999). Only inputs and the recomputed gate are enforced. The QA brief expected a refusal.
- D6 (Low): applying a no-op regroup writes a new ledger version (header `prev` chain and `created`), so the catalog file changes although nothing else does.
- D7 (Low): `--relink` does not check that the folder still matches the staged manifest; apply to a changed or deleted folder exits 0 with no warning, `doctor` reports drift/root_missing afterwards.
- D8 (Nit): text-mode incomplete message says stage "walk" while `--json` says "hash" for the same state; no progress is printed anywhere; the text "apply with:" hint does not mention `--accept-tombstones` when a blocking item exists.

## Findings about the data (not product defects)
- D9: the folder `The Complete KayKit Collection v5` on the mount is not v5. Its 28,220 non-OKF files have the same path list as the v6.1 folder, Changelog.txt says v6.1, and 60 sampled files plus Dungeon `contents.png` are byte-identical to v6.1. It also holds `okf-kaykit-assets/` (nested git repo, 38,804 files) that a folder ingest must ignore. So "add v5 from the real v5 folder" cannot reproduce §18.10; the production route (OKF `5e984888` listing + `--refs-from` v6.1) does and matches exactly.
- A scenario where a sub-pack loses more than about 10% of its blobs (my first dp attempt, 726 of 1,754 files deleted) falls below the 0.9 Jaccard, so the old slug is `gone`, a `-2` slug is minted and 200 handle_changed items are reported; IDs still carry by vote. Correct per §18.4. It also means the tombstone gate can only fire when tombstoned assets are lighter than the pack average (a pack-wide >20% loss changes the slug first); the syn pack was built to reach it.
- After `--apply` without `--relink` on a listing-added pack, `doctor` exits 4 (`no_root`) until `pack locate`.

## Not run
- Windows paths, `--sha256` folder updates after an OKF import beyond the KayKit run (hash prefix path exercised only via KayKit), MCP tools for Phase 3 (none specified), a path near the Windows length limit on the real flow (only a 300-char folder in a listing: unindexable).
- Complete `pack add --from` of the real "v5" folder (not resumable, D1).
