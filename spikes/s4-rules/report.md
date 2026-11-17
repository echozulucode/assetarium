# S4 report

Spike S4, WP-S4. Rules only, no model calls. Taxonomy is a draft.

## Coverage, before and after rule revision 1

"Before" is the first run; "after" follows the error-class fixes from the lead's review of the first sample.

| pack | T | classified before | classified after | residual families before | residual families after | tier-3 sheets after (ceil(families/24)) |
|---|---|---|---|---|---|---|
| kaykit | 0.9 | 3796 (79.45%) | 3805 (79.64%) | 454 | 444 | 19 |
| kaykit | 0.7 | 3957 (82.82%) | 3939 (82.44%) | 375 | 372 | 16 |
| kenney | 0.9 | 6018 (13.12%) | 6026 (13.13%) | 7940 | 7898 | 330 |
| kenney | 0.7 | 20038 (43.67%) | 21204 (46.21%) | 3294 | 3081 | 129 |
| limezu | 0.9 | 2102 (60.23%) | 2216 (63.5%) | 162 | 148 | 7 |
| limezu | 0.7 | 2423 (69.43%) | 2450 (70.2%) | 121 | 118 | 5 |

Units (classifiable): kaykit 4,778; kenney 45,883 (+957 kind-only); limezu 3,490 (+421 sheets).

## Kind oracle (KayKit, all 4,778 against OKF category)

1 mismatch ([['characters', 'MM4/Monster Costume/building_C_broken', 'model', False]]). Animation clips carry a rig mesh, so the rule is animation_count > 0 means animation.

## Count check (Kenney, 5 packs)

- scribble-dungeons.yaml: asset_count 281, find 281
- mini-arcade.yaml: asset_count 114, find 114
- rpg-audio.yaml: asset_count 53, find 53
- impact-sounds.yaml: asset_count 132, find 132
- car-kit.yaml: asset_count 259, find 259

YAML path total 87138 equals the sum of asset_count 87138.

## Precision (holdout)

Marked by the lead (Opus 5.5) by unit name and path, without looking at the images. "Correct" means kind and category are both right.

| pack | round 1 sample (rules tuned on it) | holdout after revision 1 | wrong in holdout |
|---|---|---|---|
| kaykit | 96/100 (96%) | 49/50 (98%) | `windturbine_tall` labelled prop, should be building |
| kenney | 90/99 (91%) | 43/49 (88%), 1 unverifiable excluded | `spike_top` labelled terrain (prop); Tappy Plane `letterS` labelled vehicle (ui); `facialHair_grey (7)` labelled equipment (character); Shooting Gallery HUD `crosshair_outline_small` labelled item-icon (cursor: the HUD force beat the crosshair rule); Light Masks `cone_c_noise` labelled fence-barrier (effect); Topdown Tanks `specialBarrel5` labelled container (weapon: tank gun barrel) |
| limezu | 91/100 (91%) | 48/50 (96%) | Worksite `Light_Tower_1` labelled building (light); `Hot_Dog_Cart_2` labelled food (prop) |

Round 1 errors at confidence 0.9 were as common as at 0.7, so the 0.9 tier is not safer as built. The holdout is small (50 per pack), so one error moves precision by 2 points.

## Residual guidance

Top-30 residual tokens per pack are in `out/report-draft.md`. Kenney is dominated by numbered `tile_NNNN` sheet slices (about 14,000 units), which no name rule can label.

## Decision

Against the WP rule (KayKit residual ≤ 10% at precision ≥ 95%):
- **KayKit: false as stated, but cheap.** After one promotion round, residual is 17.6% of units at T = 0.7 and 20.4% at T = 0.9, at 98% holdout precision. In families that is 372 residual families, 16 sheets of 24, so the tier-3 run for KayKit is tiny. Plan §5: KayKit runs tier 3 on its residual families, then the audit.
- **Kenney: rules are not enough.** 46% coverage at T = 0.7 and 88% holdout precision, below the 95% bar. 14,068 residual units are numbered `tile_NNNN` files whose names carry no meaning, so only vision can label them. Plan §5: Kenney needs tier 3 for about 3,081 residual families (129 sheets). Its rule labels that come only from folder roles (0.7) need audit before anyone trusts them; promote them to accepted only after the audit.
- **LimeZu (modernexteriors-win): rules suit the singles.** 70% coverage at T = 0.7, 96% precision, 118 residual families (5 sheets). The 421 sheets, with an upper bound of 355,328 16 px regions, need the Phase 5 slicer plus tier 3. They dominate LimeZu's real cost.
- **Plan §5 tier 1:** Kenney's `assets.json` is a file list (pack, group, folder) with no per-item category. Amend tier 1 to say so.
- **The taxonomy draft works:** 32 categories covered all three publishers. Additions it needed: `ui` allowed for item-icon. Candidates the holdout suggests: a letter/glyph category for UI letters, and a hazard category for spikes and traps.
