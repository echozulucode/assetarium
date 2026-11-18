# Phase 4 evidence

| File | What | Commit | Where it ran |
|---|---|---|---|
| `fe-4-review.md` | Fresh-eyes review of Phase 4 (0 Critical, 2 High, 5 Medium, 6 Low) with rulings; fixed in WP-45 | `80ac981` | Read-only review |
| `qa-4/` | QA-4 gate: `just ci-core` (519 tests); pathological dataset analyzed and rendered with no panic (peak RSS 49.6 MB); 48-cell sheet 0.95 s cold, 0.11-0.18 s warm (bar 2 s); MCP `preview_assets` and thumbnail resources; break attempts (old handles, tombstoned, concurrent runs with root rename, symlinked `.bin` not read); VM runs on KayKit Adventurers and Kenney Nature Kit (rig signatures shared by Knight and Rig_Medium; `fbx_vs_sibling` 125 parsed refs resolved, 750 sibling-only pairs). Only synthetic sheets are saved | `80ac981` | Container and VM |
