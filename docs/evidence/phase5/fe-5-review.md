# FE-5: fresh-eyes review of Phase 5 and the app write paths at 9c8e50b

Reviewer: `fresh-eyes-reviewer` (emulated, Opus), read-only, 2026-11-18; nothing reproduced. Recorded by the lead; line numbers refer to `9c8e50b`. No Critical findings. Fixes in WP-55; every ruling is the reviewer's smallest fix unless stated.

| ID | Severity | Finding | Ruling (WP-55) |
|---|---|---|---|
| H1 | High | The API key follows redirects: ureq keeps `x-api-key` across up to 10 redirects, even to http:// (`classify/llm.rs` 257-269; the `results_url` check covers only the first URL) | `max_redirects(0)`; any 3xx is an error; loopback test with a 302 to a second listener that must never see `x-api-key` |
| M1 | Medium | A model answer can overwrite measured facts (`rigged`, `animated`, `tile_size`) because `read_entry` keeps any taxonomy facet and an un-accepted LLM facet beats the fact facet (`llm.rs` 1409-1418, `effective.rs` 113-123) | `read_entry` keeps only the tool's facets; only `override` replaces fact-only facets |
| M2 | Medium | Tag files and `tags.yaml` are not validated against the taxonomy when the index reads them (`index/build.rs` 1116-1190) | Validate in `apply_labels` (drop out-of-taxonomy values, `facet_value_ok` for overrides) and report drops as index warnings |
| M3 | Medium | `llm_cache` is written but never read back; cached blobs are skipped forever; `ingest` fills the cache before taking the lock | `prepare` turns cached answers into LLM lines for assets without one; `ingest` writes the cache after the tag files |
| M4 | Medium | `audit accept` accepts after one verdict | Require at least min(n, 50) judged items (`--min-judged` to change it) |
| M5 | Medium | Provisional categories are invisible (folder-role-only rules labels and LLM labels carry no tag rows) | Emit a `provisional` tag row for provisional rules or LLM categories (no DDL change) |
| L1 | Low | `ASSETARIUM_LOG=trace` would print ureq's headers, including the key | Force `ureq=debug,ureq_proto=debug` in every filter |
| L2 | Low | A successful POST whose `batch.json` write fails loses the batch ID | Write the response into `submit.marker` first; the error names the batch ID |
| L3 | Low | LLM lines are never compared with the asset's current primary blob | Skip lines whose blob differs; count them as stale |
| L4 | Low | Audit sheet cells shift when IDs drop out | Take sheet and cell from `legend.cells` |
| L5 | Low | Multi-pack `tag` is not all-or-nothing | One lock across all packs |
| L6 | Low | Migrate extras can overwrite reserved member keys | Exclude the `KitMemberDef` fields from extras |
| L7 | Low | Name cleaning keeps U+2028/2029 and Cf characters | Replace Zl, Zp and Cf with a space |
| L8 | Low | Bridge trusts requests without `Origin`; POST accepts any content type | POST requires `Content-Type: application/json` and, when present, a matching `Origin` |
| — | Minor | `ingest`, `apply_edits`, `merge_kits` ignore `ASSETARIUM_LOCK_WAIT_MS`; the rules report counts labels before taxonomy drops | Honour the variable; count after drops |

Done well: every `submit` refusal before any request is built, exclusive marker before the POST; key scrubbed from errors and `Debug`, constant API base, tests on loopback with no proxy; bridge on IPv4 loopback with a Host check, write flag checked before the body, write list tested against `dispatch`; `import_into_project` requires a registered canonical project; generated and authored audit files kept apart; `migrate` read-only with caps.

Not reviewed: S4 parity of tokenization, `rules/*.yaml` content, `search/lists.rs` additions, re-grouping of Kenney packs added before v5b (no such catalog exists yet), `serve_pack_request` internals, src-tauri, UI.
