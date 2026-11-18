# QA-2b: Phase 2 re-verification after WP-25, at a9c7989

Verifier: `qa-verifier` (emulated subagent), 2026-11-17. `git rev-parse HEAD` = `a9c7989cde20d38df01a0d9775c5b146fbf12a18`; nothing changed in the tree but this folder. Binary: static build of `a9c7989` on Eric's machine's Linux VM, working only under `$HOME/qa4`, real KayKit Dungeon and Furniture packs read-only. Recorded by the lead from the verifier's hand-back. The full VM log (about 88 KB) stays at `$HOME/qa4/transcript.txt`; `transcript.txt` here is condensed.

## Result

All 10 checks pass. Five low or cosmetic defects (N1–N5) were found; none reopens C1, D1, H1, H2, M3, M4 or D2.

| # | Check | Result |
|---|---|---|
| 1 | `just ci` | PASS: exit 0; 325 tests, 0 failed, 0 ignored; fmt and clippy `-D warnings` clean (`just-ci.log`) |
| 2 | Regression | PASS: a fresh clone's `sync` writes the same 22 files, lock identical; `sync --check` and `--check --files` ok; 9 tools with `--allow-import`, 8 without; stdout pure JSON-RPC, no stderr |
| 3 | C1 / D1 with real git | PASS: (a) removed entry, (b) QA-2's exact repro (28/28 files ignored, only `.gitignore`, `assets.lock`, `assets.toml` modified), (c) renamed `vendor_dir` (22/22), (d) last asset removed (block keeps `/assets/vendor/`); `sync --check` exits 4 for every removed or changed required line and a deleted `.gitignore` |
| 4 | H1 | PASS: unedited files of a removed entry deleted, also under custom dests; edited file kept and ignored; shared texture and unlocked files left |
| 5 | H2 | PASS: wrong lock hash (clean clone and partial), `chmod 555` dest, also under `--update`: run's own files rolled back, the other 19 files byte-identical; error lists written and rolled back |
| 6 | M3 | PASS: three parallel imports × 4 rounds, 13/13 entries consistent; lock held via `flock` → exit 5 after about 10 s; two parallel syncs consistent |
| 7 | M4 | PASS: `overwrite` touches only the requested asset; `import_assets` deletes nothing; annotations `destructiveHint` true, `idempotentHint` false |
| 8 | D2 | PASS: 4 missing files restored, edited file kept, exit 5 naming it; hint `import <id> --overwrite` works |
| 9 | L3 / L6 / limit | PASS: relative `project` (four spellings) is `isError`; `--allow-import` inside the catalog (incl. `..` and symlink forms), at or inside a pack root exits 2; `limit: 0` → 1 hit, "limit 0 clamped to 1"; 101 → 100 with a warning |
| 10 | More break attempts | PASS: dests with spaces, `!`, `#`, `[x]`, `é`, nested, `Assets/Vendor` case variants, inside or above `vendor_dir` all ignored correctly; `*`, `?`, `\`, trailing dot, `.`, empty, `//`, `CON`, newline, `.GIT/`, `.Godot/`, symlinked dests refused; case-colliding dests exit 5 |

## Defects

| ID | Severity | Finding | Disposition |
|---|---|---|---|
| N1 | Low | After `import X --dest A` then `import X --dest B`, the old copies stay on disk (ignored) and `sync` never removes them, although the import output says "run `sync` to remove it". Editing `dest` in `assets.toml` and running `sync` does delete them | Issue 18 (Phase 3 backlog); the misleading hint is part of it |
| N2 | Low | With `overwrite: true`, an unrelated hand-edited file still aborts the whole import, and the error still says "or pass overwrite" without saying `overwrite` covers only the requested assets | Issue 20 |
| N3 | Low | `sync --check` checks the block text only: a user negation (`!/assets/...`) after the block un-ignores a file and `check` still says ok | Issue 20; needs a ruling on whether `check` may run git |
| N4 | Low | The >200-character path warning appears in `--json` and MCP, not in CLI text mode | Issue 20 |
| N5 | Cosmetic | Project-lock refusal says "catalog is locked"; a failed first import prints "Permission denied" without a path; a dest folder named `.gitattributes` is accepted; a rolled-back run leaves an empty dest folder; `--allow-import` on an ancestor of pack roots is accepted | Issue 20 |

## Not run

Godot editor and `.import` sidecars (issue 17); Windows paths, 8.3 names (issue 19), junctions; `commit_assets = true`; pack-side files named `.gitignore`, `project.godot`, `*.import` (no fixture pack, no writes to the asset folders allowed); H1's "src in its pack" for a src that left the manifest; a real mid-copy `FileChanged` or lock `Conflict`; killing a process mid-sync (temp-file cleanup); L4 companion cap, L5 loading wait and L6 `<catalog>` masking; concurrent MCP calls (M3 was tested with CLI processes). POSIX `fcntl` locks do not block the project lock, only `flock` does (noted, not a defect).
