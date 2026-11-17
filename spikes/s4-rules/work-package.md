# Work package: WP-S4 — How much do rules alone classify? (Phase 0, spike S4)

Written by `asset-architect` (Opus 5.5) against `2522ba3`, frozen by the lead 2026-11-17. The taxonomy is a **draft** for the contracts step, not a contract. Lead changes: no contact sheets of LimeZu (commercial) anywhere; the sample CSV is compact so the lead can review it by name and path.

## Decision / uncertainty to retire
What share of each pack can tiers 0–2 of plan §5 (file facts, publisher metadata, folder roles, name grammar) classify, with no model call and at precision ≥ 95%? How large is the tier-3 Haiku batch that remains?
- **Proves "KayKit needs almost no model use":** KayKit residual ≤ 10% of units at sample precision ≥ 95%.
- **Disproves it:** residual > 25%, or precision < 95% at every threshold that keeps residual ≤ 25%.
- **Known before running:** Kenney's `assets.json` is a file list only (categories → packs (241) → folders (445) → files), covering 22,994 of 87,138 files, almost no 3D (64 `.fbx`), no per-item category. Plan §5 tier 1 overstates it. OKF labels only kind (`assets` 4,677 / `characters` 65 / `animations` 36), not category.

## Baseline
- Assetarium `2522ba3`. Record OKF HEAD SHA. `asset-index` generated 2026-06-15.
- KayKit units: `okf-kaykit-assets/analysis/models/logical-assets.ndjson` (4,778 records, v6.1), its `name_tokens` and per-variant glTF metadata. Do not walk KayKit.
- Kenney file list: `relative_path:` lines in `asset-index/assets/kenney-all-in-one-3.5.0/packs/*.yaml` (265 files, 87,138 paths). Verify: `find -type f | wc -l` on 5 packs equals each YAML's `asset_count`.
- LimeZu: **`modernexteriors-win`** (22,999 files; 16/32/48 px) — the only LimeZu pack with hand labels (`asset-index/curated/modern-exteriors-groups.yaml`, `annotations/modern-exteriors-win.yaml`). Use `asset-index/assets/modern-exteriors-win/packs/*.yaml` or one walk (~5 min).
- VM: Python 3.10 + numpy; venv in `spikes/s4-rules/.venv`; PyYAML allowed; PNG IHDR via `struct`.

## Scope and non-goals
**Taxonomy draft** (`taxonomy.draft.yaml`, version `0-draft`); each category lists allowed kinds.
- kind (10): model, animation, sprite, tile, sheet, texture, ui, icon, audio, font.
- category (32): character, creature, weapon, tool, equipment; prop, furniture, food, container, vehicle, light, sign-decor; building, building-part, terrain, vegetation, water, road-path, fence-barrier; game-piece, effect, background; ui-control, ui-panel, cursor, input-prompt, item-icon; sfx-impact, sfx-interface, sfx-footstep, sfx-weapon, voice, music.
- facets: theme (medieval, fantasy, dungeon, sci-fi, modern-city, holiday, nature, restaurant, platformer, prototype, board-game); style (low-poly, pixel, flat-vector, 1-bit); colour (12 words + `colorN`); variant (free text); tile_size; rigged; animated; perspective (top-down, side, isometric, 3d).

**Unit per pack** (each also gets a *family* key = unit key minus variant and colour tokens):
- KayKit: OKF logical asset. Textures, `.blend`, docs are companions.
- Kenney: kit-item = (pack, basename), collapsing format folders, size folders (`Default`, `Double`) and `Previews/`. Style/colour folders stay as facets. `Spritesheet`/`Tilesheet`/`Tilemap` are kind `sheet`, `.xml` companions. Audio: one unit per file, family drops trailing `_NNN`. Docs, `.url`, `.html`, License, Preview, Sample, `Goodies` excluded and counted.
- LimeZu: each single is a unit (size folder and `NNxNN` collapsed; `Complete_Singles` merged with theme-sorter singles by name key). Sheets are kind `sheet`, theme only, never a category; their regions are reported as "not attempted (Phase 5 slicer)" with a sheet count and pixel area / tile_size² as an upper bound. `.gif` previews counted separately.

**Classified** = kind + exactly one allowed category, both at confidence ≥ T. Facets counted separately. Residual = everything else.

**Confidence by rule source:** 1.0 fact (extension, glTF skins/animations, image size/grid); 0.9 exact whole-token dictionary hit after stop list, one category, no conflict; 0.7 role from folder or pack name only; 0.5 weak (prefix hit or two categories) — always residual. Report coverage at T = 0.9 and T = 0.7.

**Rule sources:** tier 0 extension → kind, KayKit glTF facts from OKF, Kenney `.glb` JSON-chunk header, PNG IHDR for sheets and samples; tier 1 Kenney top group, pack and folder names; tier 2 `rules/<publisher>.yaml` (grammar, folder roles, dictionary) and `rules/stop.yaml`. Grammars: KayKit `Base_Part_Variant`; Kenney `kebab-case` / `snake_000`; LimeZu `ME_Singles_<Theme>_<NN>x<NN>_<Name>_<N>`. Stop list: assets, kaykit, kenney, me, singles, format words, `fbx(unity)`, default, double, sizes, version tokens; lone letters and digits become variants.

**Non-goals:** no model or API calls, no thumbnails, no Rust, no region slicing, no contact sheets. Nothing from the asset folders goes into the repository folder.

## Ownership
- Lead: freezes this WP, reviews the sample, records the decision.
- `core-engineer`, serial, no worktree, owns `spikes/s4-rules/**` (`classify_rules.py`, `rules/`, `taxonomy.draft.yaml`, `report.md`, `README.md`). `out/` and `.venv/` gitignored.
- Lead reruns the script on the committed SHA.

## Acceptance
| Requirement | Test / review | Exact evidence | Result |
|---|---|---|---|
| Unit lists | Count per pack | KayKit 4,778; Kenney and LimeZu units, families, companions, excluded; 5-pack `find` equals YAML `asset_count` | not run |
| Coverage | Per-pack table | Units, families, classified % at T = 0.9 and 0.7, residual %, facet coverage | not run |
| Kind oracle (KayKit, full) | Join to OKF `category` | characters → model+rigged, animations → animation; mismatches listed | not run |
| Precision | First 100 classified by `sha1(unit key)` per pack + 30 residual | `out/sample.csv`: id, pack, unit key (short), kind, category, rule id, confidence. Lead marks right/wrong. Precision = correct (kind + category) / classified. LimeZu also against all curated and annotated paths | not run |
| Residual guidance | Token counts | Top 30 residual tokens per pack after stop list | not run |
| Tier-3 size | Arithmetic | Residual units and families; ceil(families / 24) sheets; LimeZu sheet bound separately | not run |
| Safety | `git status` | Changes only under `spikes/s4-rules/`; no asset bytes; no network beyond pip | not run |

## Execution
1. Build the venv, pin versions in `requirements.txt`.
2. `classify_rules.py --pack kaykit|kenney|limezu` → `out/<pack>.units.ndjson`, `out/sample.csv`.
3. Stop and hand `out/sample.csv` to the lead; the lead returns the marked CSV.
4. One round of rule promotion from the top residual tokens and the lead's wrong marks (≤ 60 min), re-measure, report before and after.
5. `report.md`.

## Stops
Budget 3 hours; 5-pack count check off by > 1%; any walk over 30k files without an inventory; sample precision < 80% in a pack after one rule revision (report that rules do not suit that pack); two failed repairs without new evidence; any paid API call, any write outside the owned path, any push.

## Handoff
Coverage table, precision table, tier-3 size. **Decision rule:** residual ≤ 10% at precision ≥ 95% → "KayKit needs almost no model use" is true, tier 3 opt-in per pack, KayKit gets the audit only; 10–25% → promote top tokens once and re-measure; > 25% → false, tier 3 runs for KayKit, sized by residual families. Also amend §5 tier 1 to "Kenney: pack, group and folder only"; if LimeZu sheet regions dominate the residual, region classification becomes a Phase 5 slicer task plus tier 3.
