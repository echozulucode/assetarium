# Rule packs

One file per publisher. `default.yaml` applies to everything; a publisher pack extends it (maps merge key by
key with the publisher winning, lists append, scalars replace). Two sections:

- `grouping:` how files become assets (plan §5.1-§5.2, `RulePack::digest`). Not covered here.
- `classification:` tier-2 labelling (plan §5, §19.4.2): the frozen `ClassRules` schema in
  `crates/asset-core/src/classify/schema.rs`. Unknown keys are refused; every category, kind and facet value
  must be a taxonomy v1 term.

## How a label is decided

Order (first decision wins, `confidence` in brackets): `pack_force` / `folder_force` [0.7] → `head_last`
→ `head_first` (+ `head_first_pack`) → `phrases` → whole-token `dictionary` (+ `dictionary_overrides`,
`by_kind`, `ground_tokens` in ground folders or packs) [0.9 if the hits agree, 0.5 if they conflict] → roles
(`folder_roles`, `pack_roles`) [0.7 alone, 0.9 when two independent sources agree; a `mixed_folders` entry never
corroborates]. A name token always beats a folder role. Roles are provisional until audited. Tokens come from
`tokenize`: camelCase and digit splits, `stop` / `stop_regex` removed, `colours` and `variant_words` set aside.

## Changing a rule

1. Edit the YAML (`version:` of the pack: bump `<publisher>@<n>`; it is recorded in `tags.rules.ndjson`).
2. A token sits under exactly one category in `dictionary`. Ambiguous words (axe, shield, bar, cart, staff) are
   left out on purpose: they get a category from a role, or from tier 3.
3. Regex keys (`pack_roles`, `pack_kind`, `pack_force`, `pack_theme`, `dictionary_overrides`,
   `head_first_pack`, `style_folders`) match the sub-pack folder name. Maps are `BTreeMap`s, so **first match
   wins in sorted key order, not file order**: keep keys non-overlapping (checked for Kenney's 256 sub-packs).
   `folder_roles` keys are exact lower-case folder names, not regexes.
4. Re-measure (`classify --dry-run` per pack) and re-label a fresh holdout; see `docs/evidence/phase5/wp-52/`.
5. A taxonomy change is a proposal to Eric, never part of a rule edit. Renaming or removing a term
   invalidates cached labels.

## S4 keys that moved, changed or were dropped

| S4 key | Now |
|---|---|
| `stop.yaml`, `common.yaml` | `default.yaml` `classification:` (`common.yaml` `visual`/`audio` → `dictionary`) |
| `hazard`, `glyph` (plan §14 #17) | new dictionary categories; `spike spikes trap traps saw sawblade spikeblock` moved from `prop` (`spike`, `traps` added), `glyph glyphs letter letters digit digits alphabet` new |
| `kind_tokens` (kind → tokens) | token → kind, as the schema says |
| `style_folders` (list of folders collapsed out of unit keys) | regex → style value; only `pixel` kept (the rest was grouping, not a taxonomy `style`) |
| `group_kind` (Kenney group → kind) | dropped: a group is not a sub-pack folder. UI and icon packs stay in `pack_kind`; "an image nothing else refines is a sprite" is an engine default (open question 1) |
| `collapse_folders`, `unit_exts`, `excluded_groups` (Kenney) | dropped: grouping, owned by `grouping:` |
| `folder_force: {hud: item-icon}` (Kenney) | dropped: it beat name tokens (`crosshair_outline_small`) |
| `dictionary_overrides: {'Audio\|...': {}}` (Kenney) | dropped, empty |
| `themes`, `tile_themes` (LimeZu) | `themes` role → `folder_roles` on the theme-sorter folders (`<n>_<theme>_singles_<size>`, 3 sizes); theme facet → `pack_theme`. The per-theme dictionary overrides cannot be keyed by theme: `grass: terrain` and `curb: road-path` apply to the whole pack. `tile_themes` dropped (kind `tile` comes from facts) |
| `limezu` theme words in the stem | S4 stripped the theme before tokenising; the engine sees `ME_Singles_<Theme>_<NN>x<NN>_<Name>`. The theme words are `stop` tokens in `limezu.yaml` (they would label every unit of a theme and push the item's first word out of `head_first`) |

## Open questions for the engine (WP-51)

1. Unrefined image kind: S4 gave an image unit with no folder or pack kind role `sprite` at 0.7 through
   `group_kind`. Without that default, Kenney's rules-only coverage is 24.4 %, with it 48.0 %.
2. `folder_roles`, `mixed_folders`, `ground_folders` are exact lower-case folder names in S4; the engine must not
   treat them as regexes.
3. Facets with no key (`style: low-poly|pixel|flat-vector`, `perspective`, `rigged`, `animated`) were set in S4's
   Python; the schema has no key for them, so they must come from facts or the engine.
