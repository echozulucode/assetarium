# Phase 2 evidence

| File | What | Commit | Where it ran |
|---|---|---|---|
| `qa-2/report.md` | QA-2 acceptance: an agent over MCP imports ten real KayKit assets into the Godot demo; 8 checks pass; defects D1-D3 | `62d01f7` | Container (`just ci`) and Eric's machine, Linux VM, static build, real packs read-only |
| `qa-2/mcp-transcript.txt`, `qa-2/godot-demo/` | Condensed JSON-RPC transcript; the resulting `assets.toml`, `assets.lock` and managed `.gitignore` block | `62d01f7` | VM |
| `fe-2-review.md` | Fresh-eyes review of Phase 2 (1 Critical, 2 High, 5 Medium, 6 Low) with the lead's rulings | `62d01f7` | Read-only review |
| `qa-2b/` | Re-verification after WP-25 | `a9c7989` | Container and VM |
