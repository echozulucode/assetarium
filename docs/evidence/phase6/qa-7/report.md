# QA-7: WP-71, WP-72, WP-73 at 28da2b4

**Verdict: FAIL.** One performance bar is broken (D1, High). Every functional check passed except D2. The verifier returned this text as a message because its harness blocks report files; the lead wrote it here. The evidence files beside this report are the verifier's, committed in 8fd73cc.

Environment: 2 vCPUs, shared with FE-7 and WP-74A/C builds; the VM restarted once mid-run. `just ci` cannot run in the container (no WebKitGTK), so `ci-core` and `ci-ui` stand in for it.

## Checks

| # | Check | Result | Evidence |
|---|---|---|---|
| 1a | `just ci-core` | PASS | 785 passed, 0 failed, 1 ignored |
| 1b | `just ci-ui` | PASS | 226 passed, 2 skipped |
| 1c/d | `replay-s1` / `replay-s1-core` | PASS, unchanged | 35/35 and 55/55, the same counts as since qa-3b. The brief's 36/56 were off by one |
| 2 | Rate gate (debug build) | PASS | Windows (assets/min): 11,850 · 11,501 · 11,990 · 10,662 · 11,497. Last/first 0.970, min/median 0.927 |
| 3a | 250k `search_bench rows` | PASS | ranked_rows p95 ≤ 25.1 ms; facet_counts p95 ≤ 24.9 ms |
| 3b | 250k through the bridge | search and facets PASS; **get_cards FAIL (D1)** | facet_counts p95 71–79 ms, against 53–58 ms at 24a99ad |
| 3c | UI self-test through the bridge | PASS | 10 pass, 1 fail, 3 skip. The fail is the fixture: the rig glTF has no mesh. Protocol probes 13/13 |
| 4 | Synthetic pack through the CLI, MCP over stdio and the bridge | PASS except D2 | All 8 new extensions; 8.3 names in 3DS; MCP instructions, hidden note (plural and singular), taxonomy A–Z, rig and licence text; `pack license` exit codes 0/2/3/5; `pack` protocol 415/200/403 table; 1024/2048 views; DXF line widths |
| 5 | Security (strace) | PASS | 0 opens outside the pack for hostile TMX, SVG and 3DS references; SVG never served raw |
| 6 | Older catalog opened by HEAD (`fmt2`) | PASS | The 6 catalog files are byte-identical (SHA-256). IDs, handles and rigs unchanged. 17 index rows moved to their display media |

### get_cards at 250k (release bridges, alternating runs)

| Build | 200 rows p50 / p95 | 2,000 rows p50 / p95 |
|---|---|---|
| 24a99ad (pre-WP-73) | 1.3–1.4 / 1.8–2.0 ms | 11.4–14.7 / 15.3–17.2 ms |
| 28da2b4 | 60–66 / 68–85 ms | 583–585 / 640–660 ms |

## Defects

| ID | Severity | Defect | Routed to |
|---|---|---|---|
| D1 | High | `get_cards` is 40–45× slower and breaks the 10 ms bar for 200 rows (§19.5.4). The cause is the per-card version lookup added in WP-73 item 4: one strace of a 30-card call shows 230 index, 66 WAL and 56 cache path syscalls | WP-74C (same as FE-7 M4) |
| D2 | Medium | An MTL `map_Kd` 8.3 name is found by analysis but never drawn, and the render key ignores it (OBJ textures come from grouping companions only) | WP-74C |
| D3 | Low | MAT cards have an empty `thumbVersion` in a fresh process until their first thumbnail is served | WP-74C |
| D4 | Low | The rig line says "1 assets, 1 animations" | WP-74C |

## Not run

- `just ci` and the Tauri crate.
- Playwright first-cards latency.
- Windows checks W-71a, W-71b and W-72.
- Visual checks of the 3D, raster and MAT viewers.
- The pathological RSS bar (left to ci-core).
- Windows long paths.
- The bridge write commands.
