# QA-5 report: Phase 5 (classification) at 9c8e50b

HEAD at start and end: 9c8e50b1d1eb5ab8fe5ba46574fbe45461649509 (matches assignment). No product file changed.

Items, defects and gaps are summarised in the final message of the verifier; details below.

## Gate items
- just ci-core: PASS, 627 tests passed, 0 failed (`just-ci-core.log`). First attempt was killed by my 900 s timeout during a cold build (`just-ci-core.attempt1-timeout.log`); the rerun log has two `EXIT 0` lines because a restart left two shell wrappers writing to the same file (the first wrapper's process was lost in a session restart).
- classify on staged samples: PASS (runs, deterministic: second run `changed 0`).
- audit sample + 20 verdicts by eye + report: PASS. kenney3d (staged sample) 17/20 = 85.0 %; kaykit (staged sample) 17/20 = 85.0 %. Wrong: `coaster-steel-straight-hill-beginning` terrain (token `hill`), `stone_small5` vegetation (grey rock), `ramp-large-side` building-part, `present_B_green` sign-decor, `ammo_crate`/`ammo_crate_withLid` weapon (container).
- classify llm prepare + ingest of hand-written fixture: PASS. 2 requests / 27 families / 28 assets; fixture with an invented category, an invented kind, a duplicate cell and cell 99: `28 labels written; out of vocabulary (dropped): 2; unparsable: 2`; labels provisional. `audit accept` with no verdicts refuses (exit 4).
- tag + MCP tag_assets round trip: PASS. `tag_assets` absent from tools/list without `--allow-tagging`; with it, add works and writes `packs/<p>/tags.yaml`; invalid category/facet rejected atomically.
- migrate dry run on staged asset-index (no LimeZu pack): PASS for shape (7 kits, every path unmatched, source hash unchanged).
- injection-looking names: PASS. Appear only inside BEGIN DATA/END DATA legend lines, never in system prompt; names with control characters are refused at ingest (unindexable).
- tag edits racing classify: PASS (15 classify runs vs 30 tag edits in parallel: 30/30 edits present, no errors, rules file parses).
- read-only catalog (read-only bind mount): PASS for tag/classify (`Read-only file system` error). `mcp --allow-tagging` starts without checking writability (only fails on a call; not tested).
- hand-edited tags.rules.ndjson with a non-taxonomy category: FAIL, see D3.
- VM: pack add, classify, llm prepare, audit sample: PASS (see coverage-table.md).
- Kenney issue 24 (format folders): PASS. Platformer+Survival Kit, 1,194 files -> 233 models each with fbx+glb+obj reps in one asset, key `models/<name>`, format folder absent from the key.
- WP-53 Kenney level note: CONFIRMED. Sub-pack rules only apply when the pack is added from the level that holds the sub-pack folders (`3D assets`). Staged sample, same 100 assets: from root 62.0 %, from `3D assets` 72.0 %. At root the sub-pack becomes `3d-assets`.
- migrate asset-index on VM, real asset-index, pack `limezu-me` (ME_Theme_Sorter), collection `modern-exteriors-win`: PASS. 7 kits (city_road 41, grass_terrain 9, modular_building_system 259, condo_1_yellow 5, condo_2_gray 5, condo_3_complete 3, modern-exteriors-terrain-roles 8), 0 unmatched. `--apply` on demo only wrote `packs/limezu-me/kits.yaml`; second apply `nothing to write`. Source: 340 files, SHA-256 before == after.
- Rust vs Python coverage: LimeZu ME_Theme_Sorter 70.92 % vs 71.40 % (-0.48 pt, FAIL strictly against WP-52's "now" figure, within 0.5 pt); KayKit and Kenney full collections NOT RUN.
- Dropped taxonomy value: `neutral` (colour facet). Emitted by `rules/kaykit.yaml` line 16 `colour_folders: [..., neutral]` (Platformer Pack `gltf/neutral/` folder); taxonomy v1 colour enum has no `neutral`. Removing it from a rules-dir copy removes the warning (verified).

## Defects
- D1 (medium): `colour_folders` value `neutral` is outside taxonomy v1; the writer drops it with a warning on every classify, the rule-pack validator does not catch it (facet_ok is applied to `colour_aliases` but not `colour_folders`). All neutral-folder Platformer assets lose their colour facet silently except for the warning count. Repro: classify kaykit on the staged sample.
- D2 (low): `taxonomy --json` marks `color1` `inTaxonomy: false` (count 4) although the writer accepts it as `colorN`; the listing and the validator disagree.
- D3 (low/medium): a hand-edited non-taxonomy category in a generated `tags.rules.ndjson` (`spaceship-hull`) is indexed and served by `show`/`search -c`; `doctor` says `no problems`. Next classify heals it. Repro: edit one line, `scan`, `search -c spaceship-hull`.
- D4 (low): `audit report` prints `kind: 0.0000` when no kind verdicts were given (field never judged); disagreement lines print `verdict None`. Verdict ids not in the sample are silently ignored. `audit accept` with zero verdicts says accuracy 0.0 instead of "no verdicts".
- D5 (low): `tag --remove X` on a tag the overlay had added leaves a `remove: [X]` entry instead of cancelling the add.
- D6 (info): LimeZu Singles folder gives 62.8 % at its own level and 64.8 % from the parent; engine result depends on the add level for LimeZu too.
- D7 (info): a filename with `:` is "unindexable" on Linux (warned); not a Phase 5 defect.

## Not run
Full KayKit v6.1 and full Kenney measurement; LimeZu 32x32/48x48; `classify llm submit/fetch/status` (forbidden); `audit accept` success path; `doctor` on VM (a combined command hung past 100 s; the cause was not isolated: kits/apply/hash were each fast alone); audit verdicts for VM packs (sheets are on the VM and cannot be viewed from here; sample files only); `mcp --allow-tagging` on a read-only folder at call time; Windows paths.
