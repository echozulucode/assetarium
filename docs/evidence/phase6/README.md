# Phase 6 evidence

| File | What | Commit | Where it ran |
|---|---|---|---|
| `fe-6-review.md` | Fresh-eyes review of the desktop app (0 Critical, 1 High, 3 Medium, 10 Low) with rulings; fixed in WP-65 | `561ed5e` | Read-only review |
| `qa-6/` | QA-6 gate through the release dev bridge: `ci-core` 636 and `ci-ui` 118 tests; every UI state except the folder tree (D1); self-test 12/12 and 33/33 `pack` probes; CORS, Host and write gating; hostile names; import through the app; the static bridge on the VM; search to first cards p95 140 ms on the 207-asset real sample, but 389–1,464 ms at 250k synthetic assets (bar 150 ms); scroll ≥ 56 fps; renderer ≤ 330 MB. Only synthetic or UI-chrome screenshots are saved | `561ed5e` | Container and VM |
