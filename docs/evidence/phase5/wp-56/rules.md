# WP-56 rule tuning (rules/*.yaml only, no taxonomy change)

Source: QA-5 audit errors (issue 26) and WP-52 "still wrong" notes. Versions bumped: `default@2`, `kenney@2`,
`limezu@2` (kaykit unchanged). Tests: `crates/asset-core/tests/wp56_backlog.rs::audit_rule_tuning`,
`::kenney_skins_folder_is_a_texture`.

| Asset | Before | After | Change |
|---|---|---|---|
| `ammo_crate`, `ammo_crate_withLid` | weapon (conflict `ammo`/`crate`) | container | default `phrases: ammo crate: container` |
| `present_B_green`, gift box | sign-decor | prop (`present`, `presents`, `gift`); `gift box` / `present box` container | default: three tokens moved sign-decor -> prop; two phrases |
| `windturbine_tall` | prop | building | default: `windturbine` moved prop -> building |
| `Hot_Dog_Cart_N` | food (phrase `hot dog` consumes two tokens) | vehicle | limezu `head_last: {cart: vehicle}` (phrases are bigrams; a trigram needs an engine change) |
| Kenney `coaster-*-hill-*` | terrain (`hill`) | road-path | kenney `head_first_pack: 'Coaster Kit': {coaster: road-path}` |
| Kenney `ramp-*` | building-part | terrain | kenney `dictionary_overrides` for `Nature\|Survival\|Platformer\|Prototype\|Coaster Kit`: `ramp: terrain` |
| Kenney `stone_small5` | vegetation (Nature Kit role) | terrain | same override: `stone`, `stones: terrain` |
| Kenney `Skins/*` PNGs | sprite | texture | kenney `kind_folder_roles: skins: texture` |

Left alone: LimeZu `School_Entrance_Ramp` stays building-part (default). The Kenney override is restricted to
3D kit names because an unrestricted key also hit audio (`stoneHit1` Foley Sounds went sfx-impact -> terrain;
caught by the parity run, dictionary overrides are not media-aware).
Caveat: the exact Kenney pack folder of `stone_small5` and `ramp-large-side` is not in the audit evidence;
the key lists the likely 3D kits. If a unit stays wrong, add its pack name to that key.

## S4 holdout parity (`WP51_EMBEDDED=1 cargo test -p asset-core --test wp51_parity -- --nocapture`)

Agreement of the embedded rules with S4's labels (150 rows). S4's labels for the changed assets are the wrong
ones, so a drop here is the intended effect.

| pack | before | after |
|---|---|---|
| kaykit | 48/50 | 46/50 (`present_sphere_B_yellow` sign-decor -> prop, `windturbine_tall` prop -> building) |
| kenney | 44/50 | 44/50 |
| limezu | 41/50 | 40/50 (`Candies_Cart_3`, S4 prop, was None before and is now vehicle; still a diff either way) |
| total | 133/150 | 130/150 |

Confidence agreement unchanged (50, 16, 42). The test asserts a threshold and fails in embedded mode both before
and after (it did before this WP). `wp51_rules_v5b` (embedded-pack validation) passes: 4/4.
