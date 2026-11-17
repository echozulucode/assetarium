# Work package: WP-S1 — Identity replay KayKit v5.0.0 → v6.1.0 (Phase 0, spike S1)

Written by `asset-architect` (Opus 5.5), frozen by the lead 2026-11-17.

## Decision / uncertainty to retire
Do plan §3 rule 2's matching steps (blob first, then normalized key, then mint, with unmatched old files tombstoned) keep every unchanged payload's ID across v5 → v6.1, and does each new or changed payload get exactly one ID?
- **Proves it:** the counts match the oracle below, no ID is assigned twice, and no v5 file with an identical payload in v6.1 is tombstoned.
- **Disproves it:** any model file (`.fbx .gltf .glb .bin .obj .mtl`) is tombstoned or minted when its payload still exists, or an old ID ends up on two v6.1 paths.
- **Known hazard:** taken literally, "same blob → same asset" is ambiguous. A dry run on the OKF indexes found 5,631 v6.1 files whose blob has more than one v5 path, and 8 Mystery Monthly 6 rig animations that are byte copies of Adventurers / Character Animations files that still exist. A literal reading gives these 8 new files old IDs. The spike tests the refined rule (claim each old file once; a blob match only counts if the old path is still unclaimed) and reports the literal rule next to it.

## Baseline
- Assetarium `16ce250`, clean.
- OKF repo: v5 index = `git show 5e984888:sources/path-index.ndjson` (27,801 records); v6.1 index = `sources/path-index.ndjson` at OKF HEAD (28,210). Record the HEAD SHA.
- Live folder `The Complete KayKit Collection v6.1`: 28,220 files. Exactly 10 are not in OKF, all `*.url` shortcuts (4 at root, 6 `Animations/Click here….url`).
- VM: Python 3.10 with numpy. Record the `blake3` version if it installs.

## Scope and non-goals
**Unit: files decide pass/fail.** If every file carries, every asset carries. Also produce a crude logical rollup (key minus format folder and extension), report only. It does not reproduce OKF's 4,778; Phase 1 owns grouping, companions and the 4,778 / 18,219 check.

**Sub-pack slug.** Never derived from the folder name. Assign it by blob overlap: a v6.1 top folder inherits the slug of the v5 folder whose blob-set Jaccard is ≥ 0.9, otherwise it gets a new slug. Dry run: 0.975 for Dungeon Remastered→Pack, 1.000 for MM4 and MM5, ≤ 0.022 for MM6. Write the slugs to `out/subpacks.yaml` and print them in the report.

**File key** = `(sub-pack slug, relative path below the top folder)`:
- `\` becomes `/`, Unicode NFC, lowercase.
- Format folders (`fbx`, `fbx(unity)`, `gltf`, `obj`), variant folders (`Color1..8`, `blue`) and the extension all stay. Stripping them makes `.gltf`/`.bin` and colour variants collide.
- No regex stripping of version suffixes: the folder name is publisher text.
- Root files take slug `<root>`.

**Logical key** = file key with format-folder segments and the extension removed.

**Ignore rule:** `*.url` is excluded and its count reported (10 expected). This reconciles 28,220 with 28,210.

**Matching order (refined):**
1. Same key and same blob → unchanged.
2. Blob of an unclaimed old file → moved (prefer the same slug).
3. Same key, unclaimed, different blob → content changed.
4. Otherwise → mint.
5. Unclaimed old files → tombstone.

**Non-goals:** no Rust; no ledger format; no thumbnails. Never copy, open or parse asset bytes beyond hashing.

## Ownership
- Lead: freezes this WP, reviews, records the decision in `docs/`.
- `core-engineer`, serial, no worktree: owns `spikes/s1-identity/**` only (`hash_release.py`, `reconcile.py`, `README.md`, `report.md`; `out/` and `.venv/` are gitignored).
- Lead reruns `reconcile.py` on the committed SHA (Phase 0 has no `qa-verifier`).

## Acceptance
Predicted values come from the architect's dry run on the OKF indexes. The live hashes must reproduce them.

| Requirement | Test / review | Exact evidence | Result |
|---|---|---|---|
| Live hashes equal OKF | Join live SHA-256 to OKF v6.1 by path | 28,210 equal, 0 mismatched, 10 `.url` live-only | not run |
| v5 baseline readable | `git show` record count | 27,801 records | not run |
| File level, refined rule | `reconcile.py` | unchanged 25,102; moved with same key 2,678; moved by blob only 1; changed 6 (Changelog, License, 4 Dungeon PNGs); minted 423 (400 MM6 + 8 MM6 rig copies + 15 Dungeon samples); tombstoned 14 (Dungeon samples); sum 28,210 | not run |
| Oracle: OKF source-diff | Compare classes | `identical_in_place` 25,102 equal; `changed_in_place` ⊂ changed set; removed − moved = tombstones | not run |
| Oracle: plan §1 | Reconcile in the report | 2,680 vs 2,678 + 1; 19 = 14 tombstoned + 4 Dungeon changed + 1 blob-only move; ~430 new = 423 minted | not run |
| No double assignment | Assert per run | 0 old IDs on more than one new path (refined); literal-rule count reported (expected 8) | not run |
| Model files keep IDs | Filter by model extension | 0 model files minted or tombstoned outside MM6 | not run |
| Logical rollup (info) | Grouped counts | about 5,698 groups: 5,510 carried, 6 changed, 182 minted, 14 tombstoned | not run |
| Hash cost | One read, two hashers | Wall time, MB/s, CPU seconds for SHA-256 vs BLAKE3; in-RAM rehash of one 76 MB pack | not run |
| Safety | `git status`, `git diff --stat` | Changes only under `spikes/s1-identity/`; no asset bytes in git | not run |

**Pass:** every exact-evidence row matches with 0 deviation, or each deviation is itemized by path and explained. Then the decision is "adopt the refined rule 2", and the lead amends plan §3.

## Execution
1. `python3 -m venv spikes/s1-identity/.venv && .venv/bin/pip install blake3` (pin the exact version in `requirements.txt`)
2. `GIT_OPTIONAL_LOCKS=0 git -C "<okf>" show 5e984888:sources/path-index.ndjson > out/v5.okf.ndjson`
3. `nohup .venv/bin/python hash_release.py "<v6.1 root>" out/v61.manifest.ndjson > out/hash.log 2>&1 &` — resumable (append NDJSON, skip paths already written); poll with `wc -l`; each shell call is capped at 180 s, the full pass takes about 5 min.
4. `.venv/bin/python reconcile.py out/v5.okf.ndjson out/v61.manifest.ndjson <okf>/generated/change-impact/collection-v5-to-v6-1-source-diff.json > report.md`

Only paths, sizes and hashes leave the asset folders. KayKit is read-only.

## Stops
- `git show` fails, or the record count is not 27,801. Do not fall back to path+size; ask the lead.
- Live file count is not 28,220, or any SHA-256 mismatches OKF: report the diff and stop.
- More than 10 files deviate from the prediction in any class without an itemized explanation.
- Hashing not finished after 15 min.
- `pip` blocked: skip the BLAKE3 timing, mark that row not run, continue.
- Two failed repairs without new evidence.
- Any write outside `spikes/s1-identity/`, any network use beyond `pip`, or any push.

## Handoff
- `report.md` with every count, the slug map and the deviation list; the lead commits.
- Which rows passed, which failed, which were not run.
- Lead decides whether refined rule 2 goes into plan §3 and whether Jaccard ≥ 0.9 slug inheritance is the D5 mechanism.
