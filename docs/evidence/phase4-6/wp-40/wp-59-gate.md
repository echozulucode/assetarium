# Phase 5 gate — QA-5 and FE-5

**When:** WP-51…WP-54 merged. Exit evidence (plan §8 Phase 5): "Rule coverage and model residual measured per pack; audit accuracy recorded".

## QA-5

Container: `just ci-core`; `classify` on the staged-sample temp catalog; `audit sample` → fill 20 verdicts by eye from the sheets → `audit report`; `classify llm prepare` and `ingest` of a hand-written fixture result; `tag` and MCP `tag_assets` round trip; `migrate asset-index` dry run on the staged `asset-index` (no LimeZu pack in the container: expect every path unmatched, report shape checked).

VM (demo catalog `$HOME/demo-v5`; ≤ 180 s per call; no network calls): `pack add` the LimeZu `modernexteriors-win` folder in budgeted chunks or a ≤ 3,000-file subfolder containing `ME_Theme_Sorter_16x16`; `classify` on all demo packs → coverage table per pack vs S4; `classify llm prepare` per pack → residual families and sheets vs plan §5 (KayKit 16, Kenney 129, LimeZu singles 5, scaled to the subset); `migrate asset-index` → kits and unmatched list; `audit sample` per pack (verdicts left for the curator).

Try to break: tag edits racing `classify`; a hand-edited `tags.rules.ndjson` with a non-taxonomy value; `--allow-tagging` with read-only catalog folder; prompt-injection-looking file names in a fixture pack (must appear only in quoted legend data).

## FE-5 focus

Generated vs authored separation (audits, tags), catalog lock coverage of every new writer, the submit path's refusals and key handling, taxonomy validation before writes, effective-label precedence, and that no test or recipe can reach the network.
