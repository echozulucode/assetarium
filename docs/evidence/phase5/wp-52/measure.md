# WP-52 measurements (S4 Python on the new YAML; WP-51 engine not merged)

Every number here came from S4's Python (`spikes/s4-rules/classify_rules.py`, patched as `s4_wp52.patch`:
reads `rules/*.yaml` through the frozen schema's keys, merges default + publisher, sorts maps by key like the
Rust `BTreeMap`s, validates against taxonomy v1, and takes the path listings from `/tmp`). Inputs: OKF
`logical-assets.ndjson` (KayKit, 4,778 logical assets), `asset-index` path YAMLs (Kenney 87,138 paths,
LimeZu 22,999), the Kenney `.glb` fact cache from S4. Same unit definition as S4. No `classify --dry-run` run:
`Engine::classify` is `todo!()` on this branch. Kenney was run with `IMG_DEFAULT=sprite` (open question 1 in
`rules/README.md`).

| pack (T = 0.7) | S4 | now | target | units | residual families (sheets of 24) |
|---|---|---|---|---|---|
| KayKit | 82.44 % | 82.44 % (3,939) | >= 82.4 %, <= 372 families | 4,778 | 372 (16) |
| Kenney | 46.21 % | 48.03 % (21,986) | >= 46.2 % | 45,775 (+1,065 kind-only) | 2,809 (118) |
| LimeZu singles | 70.20 % | 71.40 % (2,492) | >= 70.2 % | 3,490 (+421 sheets, kind-only) | 110 (5) |

T = 0.9: KayKit 79.64 %, Kenney 11.08 % (S4 13.13 %: the group+pack agreement that lifted kind to 0.9 is gone),
LimeZu 64.90 %. Kenney without the engine default for unrefined images: 24.36 % at T = 0.7, 5,724 families.
Kenney: 7,704 classified units rest on a pack or folder role alone (provisional); 14,083 of the 23,789
residual units are numbered tile/slice names. Kenney unit total moved from 45,883 to 45,775: 108 `Retro
Textures` PNGs are now kind `texture` (pack_kind) and leave the denominator.

## Holdout (fresh, disjoint from S4's round 1 and holdout; 50 per pack, next by sha1 of the unit key among T >= 0.7)

Labelled by name by the taxonomy-curator (not by images: `preview` is not on the VM), as S4 did.
`holdout-labels.csv` has every row.

| pack | correct | precision | target | wrong |
|---|---|---|---|---|
| KayKit | 48/50 | 96.0 % | 98 % | `Skeleton_Shield_Large_B` creature (equipment); `shield_red_full` character (units-folder role) |
| Kenney | 47/48 (2 unverifiable excluded; 47/50 = 94.0 % counting them wrong) | 97.9 % | 88 % | Animated Characters `Skins/farmerA` sprite (texture) |
| LimeZu | 49/50 | 98.0 % | 96 % | `Basketball_Court_1` prop (ground) |

KayKit misses 98 % by one unit on a 50-row sample; neither error comes from a rule changed in this WP
(`dict:skeleton` and the `units` folder role are S4's). The S4 holdout errors fixed by the new rules:
`spike_top` (hazard), `letterS` (glyph), `facialHair` (head_first `facial`), `cone_c_noise` (pack_force Light
Masks), `crosshair_outline_small` (folder_force dropped), `specialBarrel5` (Tank packs barrel override), `Light_Tower`
(phrase). Still wrong from S4: `windturbine_tall`, `Hot_Dog_Cart_2` (phrase `hot dog` beats `cart`).
Those fixes were made after S4's holdout, so that holdout was not re-used.
