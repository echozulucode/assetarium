# Godot demo project (Phase 2 acceptance)

A minimal Godot 4 project for the QA-2 run: an agent finds and imports ten assets through
the Assetarium MCP server (`import_assets`) or the CLI. Only these files are committed:
`project.godot`, `assets.toml`, `assets.lock`, `.gitignore` (the managed block `sync` writes; it is required even with no assets) and this README. `assets.toml` lists no assets yet.

Use it from a copy or in place:

```text
assetarium-cli sync --check          # offline; passes on a machine with no catalog or packs
assetarium-cli import <ID|HANDLE>…   # copies assets + companions under assets/vendor/<pack>/
assetarium-cli sync                  # on a fresh clone: restores the locked files from the packs
```

Imported files go under `assets/vendor/` (or an explicit `--dest`) and are kept out of git by
the managed block `sync` writes into `.gitignore`; `assets.toml` and `assets.lock` hold IDs,
handles, project-relative paths and hashes only, never an absolute path or an asset binary.
For the MCP server, start it with `--allow-import <path to this folder>`.
Godot's `.import` files and `.godot/` are never written, deleted or reported by Assetarium.
