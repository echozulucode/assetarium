# Open questions for Eric (contract v5)

Only what needs Eric. Each has a default so work proceeds while he is away; every default is cheap to reverse before he uses the prototype.

| # | Question | Default (work proceeds on it) | Cost of changing later |
|---|---|---|---|
| 1 | **First paid classification run.** Which Haiku model ID, and what spend cap? The batch docs show Haiku 5.5 batch prices ($0.05 / $0.25 per MTok, prompts ≤ 100k tokens) but no model ID string | `claude-haiku-5-5` as the default (`--model` overrides); nothing is submitted until Eric runs `classify llm submit <batch> --max-usd X` himself with his `ANTHROPIC_API_KEY`. `prepare` prints the estimate first (plan §5: KayKit ≈ 16 sheets, Kenney ≈ 129, LimeZu singles ≈ 5) | none: `prepare` is offline and repeatable |
| 2 | **Pack slugs for his real catalog** (slugs are permanent once projects reference them). Which folders become packs? | `kaykit-complete` (plan decision 19 sequence); `kenney-all` = `Kenney Game Assets All-in-1 3.5.0`; `limezu-modern-exteriors` = `modernexteriors-win`; `limezu-modern-interiors` = `moderninteriors-win-41.4`. The non-Windows duplicate `Modern_Interiors_v41.4` is not added (same content, `doctor` would report it). Nobody adds packs to the real catalog until Eric says so; QA uses `$HOME/demo-v5` | free until a game project locks an asset; then a pack can only be renamed by re-adding |
| 3 | **FBX grouping** (contract §14 #4): switch FBX companions from the sibling heuristic to parsed FBX references? | Not in v5. Phase 4 measures agreement on KayKit and Kenney (WP-41 `fbx_vs_sibling`); the switch is a later `pack regroup` with its human gate | one regroup per pack |
| 4 | **Regions** (contract §14 #11): mint LimeZu tiles as assets with their own IDs? | Deferred. Sheets are assets of kind `sheet` with a detected grid; the app slices them and copies `col,row`; kits address tiles as `{id, tile: [col,row]}`. Regions become the first item after the prototype if he wants single tiles imported into Godot | adds IDs later; nothing to undo |
| 5 | **Retiring `asset-index`** (plan decision 5): after `migrate asset-index`, is the migrated kit list (with its unmatched paths) good enough to retire it? | Migrate on the demo catalog and show him the report; do not delete or move `asset-index` (it is his folder) | none |
| 6 | **Prototype installer**: unsigned NSIS, no updater, SmartScreen warning on first run — acceptable for the prototype? | Yes (updater and signing stay Phase 7 proper) | adding the updater later is Iconarium's `updater-key` recipe |
| 7 | **App icon and name** | "Assetarium" with a plain generated "A" icon | replace `public/icon.svg`, rerun `tauri icon` |

Lead decisions, not Eric's (listed so they are not mistaken for open): the `assetarium-app` crate and dev bridge (§19.9 deviations 1–2); the ui-engineer role-file change (configuration: the lead's call, recorded in `stubs/lead-owned.diff`); v5a/v5b split; WebP with a PNG fallback.
