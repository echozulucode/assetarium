# FE-2: fresh-eyes review of Phase 2 at 62d01f7

Reviewer: `fresh-eyes-reviewer` (emulated, Opus), read-only, 2026-11-17. Nothing was run. Recorded by the lead from the reviewer's hand-back; line numbers refer to `62d01f7`. Rulings and the fix work package (WP-25) are in the last column.

| ID | Severity | Finding | Ruling |
|---|---|---|---|
| C1 | Critical | The managed `.gitignore` block is built only from the new lock (`project/sync.rs` 545-555, 966-969). Files sync leaves on disk lose their ignore line: (a) a removed `dest` entry, (b) a changed `dest`, (c) a renamed `vendor_dir`, (d) the last asset removed, which removes the whole block. `sync --check` still says ok. Breaks I7: a commercial binary can be committed | Block always has `/<vendor_dir>/` while `commit_assets = false`, plus dest lines for the new lock ∪ every old-lock file still on disk; `sync --check` verifies every locked or kept file is ignored; real `git check-ignore` tests for (a)-(d) |
| H1 | High | Files of a removed or moved `dest` entry are never deleted (`sync.rs` 1021-1040): deletion only looks under `vendor_dir` and current dests. The "src in its pack" condition of §11 is not checked | Delete any old-lock file that still has its locked hash, passes `file_target` and whose `src` is in the pack's manifest; otherwise `kept` (and still ignored) |
| H2 | High | A partial failure (hash mismatch, sharing violation, `FileChanged`, lock `Conflict`) leaves copied files that no lock records; a failed first import removes the block; a failed `--update` blocks the next plain `sync` with `dest_exists` | On error, remove files this run created; leave pre-existing files; report what was written and removed |
| M1 | Medium | `.git`/`.godot` is only rejected on the string (`project/toml.rs` 86-99); an NTFS 8.3 name such as `GIT~1/hooks` reaches `.git/hooks` | Reject `.git`/`.godot` components after canonicalization (case-insensitive) |
| M2 | Medium | Temp files `.<name>.assetarium-<pid>-<n>.tmp` sit beside targets with no ignore line; Ctrl-C leaves asset bytes un-ignored | Ignore the temp pattern; clean this run's temp files on error |
| M3 | Medium | No project lock; parallel `import_assets` calls race on `assets.toml` and `assets.lock` | Exclusive lock on `<project>/.assetarium/lock` across plan→apply |
| M4 | Medium | `import_assets` is annotated non-destructive and idempotent, but `overwrite` applies to every re-resolved entry and the deletion pass runs on import | `overwrite` only for requested entries; import never deletes; `destructive_hint = true`, `idempotent_hint = false` |
| M5 | Medium | Godot 4 may extract embedded GLB textures beside a `.glb` in a dest folder, outside the block | Cannot be checked without Godot: issue for Eric's Windows/Godot pass |
| L1 | Low | Block filter compares lower-cased paths; git is case-sensitive on Linux | Exact-byte comparison for the block |
| L2 | Low | `RESERVED_ROOT_FILES` check never fires; pack files named `.gitignore`, `.gitattributes`, `.gdignore`, `project.godot`, `*.import` can land in a dest and change git or Godot behaviour | Refuse those names anywhere in a dest or vendor tree |
| L3 | Low | `ImportRequest.project` may be relative | Require absolute |
| L4 | Low | `get_asset`/`resolve_asset_files` return every companion; a sibling image folder makes that unbounded; the 200-file message is wrong for one large asset | Cap at 200 per format with `truncated`; distinct message |
| L5 | Low | The first `CatalogReader::open` runs under the tokio mutex; every tool call waits with no timeout | Open outside the lock; bounded wait with a clear error |
| L6 | Low | No >200-character path warning (§14 #10); `--allow-import` not checked against pack roots or the catalog (I5); some MCP errors lack `<catalog>` masking | Implement all three |

Done well, per the reviewer: write tools hidden without `--allow-import`, allowed folders compared component by component; links refused at every segment and `.gitignore` never written through a link; `copy_verified` hashes while streaming and re-hashes on disk; `sync --check` truly offline, CRLF kept, damaged markers refused; selector-change refusal, duplicate selectors and dest collisions handled; stdout clean.

Not reviewed: `dto.rs`, the rest of `index/read.rs`, `commands/{folders,tags,taxonomy,kits,related}.rs`, `mcp_asset_discovery.feature`, the tests, `yamlio::update_toml`, `search/catalog.rs`.
