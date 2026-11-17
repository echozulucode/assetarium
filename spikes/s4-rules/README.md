# Spike S4: how much do rules alone classify?

Phase 0 spike. Measures what share of KayKit, Kenney and LimeZu (Modern
Exteriors) units tiers 0-2 of plan section 5 classify with no model call.
Frozen scope: `work-package.md`. Taxonomy is a draft (`taxonomy.draft.yaml`).

## Run

```
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt
ASSETS=<game-assets root>        # read-only; contains asset-index/ and the KayKit OKF repo
.venv/bin/python classify_rules.py --pack kaykit --assets-root "$ASSETS"
.venv/bin/python classify_rules.py --pack kenney --assets-root "$ASSETS"   # reads .glb JSON headers, cached in out/
.venv/bin/python classify_rules.py --pack limezu --assets-root "$ASSETS"
.venv/bin/python classify_rules.py --pack kenney --check-counts --assets-root "$ASSETS"
```

Options: `--out DIR` (default `out/`, gitignored), `--rules-dir DIR`,
`--glb-budget-s N` (Kenney glb header reads are resumable; rerun until
`glb_remaining` is 0), `--no-glb`. No absolute machine paths are stored; roots
are arguments. No network, no model calls. Nothing is copied from the asset tree.

## Inputs

- KayKit: `<OKF repo>/analysis/models/logical-assets.ndjson` (OKF HEAD is recorded in the summary).
- Kenney: `asset-index/assets/kenney-all-in-one-3.5.0/packs/*.yaml` (path inventory), `.glb` JSON chunks.
- LimeZu: `asset-index/assets/modern-exteriors-win/packs/*.yaml`, `asset-index/annotations/modern-exteriors-win.yaml` (oracle).

## Rules (`rules/`)

- `stop.yaml`: stop list, variant words, colour words.
- `common.yaml`: whole-token dictionary (visual, audio), head-noun rules, phrases, ground tokens, per-kind overlays.
- `kaykit.yaml`, `kenney.yaml`, `limezu.yaml`: grammar, folder and pack roles, forces, facets.

Confidence: 1.0 fact; 0.9 exact whole-token hit (one category) or two independent
role sources; 0.7 one role source (mixed-content folders never exceed 0.7); 0.5 weak/conflict (always residual).
Kinds without a category (sheet, texture, font) are reported as kind-only, outside the denominators.

## Outputs (`out/`, gitignored)

`<pack>.units.ndjson`, `<pack>.summary.json`, `sample.csv` (first sample),
`sample-holdout.csv` (disjoint from `sample.round1.csv`), `report-draft.md`.
