# Runbook: the prototype on Eric's Windows machine

This is the exact sequence for trying the prototype on your own packs. Every command only **reads** the pack folders under `C:\resources\game-assets`; Assetarium writes to the catalog repository, its index and caches in `%LOCALAPPDATA%\com.echozed.assetarium\`, and (when you import) your game project. Times are from the Linux VM over the folder mount; natively they are much shorter.

Status of the numbers below: measured in QA-3 (KayKit), QA-4 (previews) and QA-5 (classification); see `docs/evidence/`.

## GUI route (no CLI needed)

Everything below can be done in the app (`just dev`):

1. Setup screen → **New catalog…** → `C:\Projects\assetarium-catalog` (git init on).
2. KayKit v5: extract the listing once (`git -C "C:\resources\game-assets\The Complete KayKit Collection v5\okf-kaykit-assets" show 5e984888:sources/path-index.ndjson > %TEMP%\v5.okf.ndjson`), then **Add pack…** → "Add an older release from a hash listing": file `%TEMP%\v5.okf.ndjson`, format `okf`, references from `C:\resources\game-assets\The Complete KayKit Collection v6.1`, pack ID `kaykit-complete`, version `5.0.0`, rule pack KayKit, ignore `*.url`.
3. **Packs** → kaykit-complete → **Update…** → folder `The Complete KayKit Collection v6.1`, version `6.1.0` → review the report (expect no blocking item) → **Apply** with "point the pack at this folder" on.
4. **Add pack…** for each Kenney top folder (`3D assets`, `2D assets`, `UI assets`, `Audio`) and for `modernexteriors-win`; the pre-check suggests IDs and rule packs.
5. Settings → **Command line & MCP** shows the CLI path and the `claude mcp add` command to copy.

The CLI steps below do the same thing.

## 0. Build once

```powershell
cd C:\Projects\assetarium
just ci            # full gate incl. the Tauri shell (first Windows run: W1 in the checklist)
just install-cli   # assetarium-cli on PATH (or use `just cli …` instead of `assetarium-cli …`)
```

## 1. Create the catalog repository

```powershell
mkdir C:\Projects\assetarium-catalog
git -C C:\Projects\assetarium-catalog init
$env:ASSETARIUM_CATALOG = "C:\Projects\assetarium-catalog"   # or pick it in the app's setup screen, which writes config.toml
```

The catalog holds manifests, the ID ledger, tags, kits and audits: commit it after each step below (`git -C C:\Projects\assetarium-catalog add -A; git commit -m "…"`). It never holds an asset file or an absolute path.

## 2. KayKit: v5 first, then update to 6.1.0 (plan decision 19)

The folder named `The Complete KayKit Collection v5` holds v6.1 content (issue 22), so v5 comes from the OKF listing, with references borrowed from the identical bytes in v6.1.

```powershell
$GA = "C:\resources\game-assets"
git -C "$GA\The Complete KayKit Collection v5\okf-kaykit-assets" show 5e984888:sources/path-index.ndjson > $env:TEMP\v5.okf.ndjson

assetarium-cli pack add kaykit-complete --from-manifest $env:TEMP\v5.okf.ndjson --format okf --version 5.0.0 `
  --rules kaykit --sha256 --ignore "*.url" --refs-from "$GA\The Complete KayKit Collection v6.1" --title "The Complete KayKit Collection"
# expect: 27,801 files, 5,512 assets

assetarium-cli pack update kaykit-complete --from "$GA\The Complete KayKit Collection v6.1" --version 6.1.0
# stages a report (path printed); expect files unchanged 25,102 / moved 2,679 / changed 6 / new 423 / removed 14,
# assets unchanged 4,854 / moved 638 / changed 6 / new 168 / tombstoned 14 / revived 0; no blocking item

assetarium-cli pack update kaykit-complete --apply <report.json printed above> --relink
```

If a command prints "run the same command again" (exit 6), run it again: hashing resumes. On Windows this should not happen without `--budget-secs`.

## 3. Kenney and LimeZu

```powershell
# Kenney: the rule pack matches sub-pack names (e.g. "Platformer Kit"), so add each top folder of the bundle as its own pack
# (QA-5: the same sample classified 62 % added from the root, 72 % added from "3D assets").
$K = "$GA\Kenney Game Assets All-in-1 3.5.0"
assetarium-cli pack add kenney-3d    --from "$K\3D assets"  --version 3.5.0 --rules kenney --title "Kenney 3D assets"
assetarium-cli pack add kenney-2d    --from "$K\2D assets"  --version 3.5.0 --rules kenney --title "Kenney 2D assets"
assetarium-cli pack add kenney-ui    --from "$K\UI assets"  --version 3.5.0 --rules kenney --title "Kenney UI assets"
assetarium-cli pack add kenney-audio --from "$K\Audio"      --version 3.5.0 --rules kenney --title "Kenney Audio"
assetarium-cli pack add limezu-modern-exteriors --from "$GA\modernexteriors-win" --version 1 --rules limezu --title "LimeZu Modern Exteriors"
assetarium-cli pack add limezu-modern-interiors --from "$GA\moderninteriors-win-41.4" --version 41.4 --rules limezu --title "LimeZu Modern Interiors"
```

Pack slugs are permanent once used (WP-40 open question 2): change them before the first `pack add` if you prefer others. Kenney's `Archive`, `Early access`, `Goodies`, `Icons` and `Other` folders can be added the same way if you want them. For LimeZu, add the folder that holds the theme-sorter folders (`modernexteriors-win`); QA-5 measured about 2 points less when a deeper folder was added. `Modern_Interiors_v41.4` is a duplicate and is skipped. Licences can be recorded with `--license`.

## 4. Analyze, thumbnails, classification

```powershell
assetarium-cli analyze        # metadata for every glTF/OBJ/FBX/image/audio/font (rig signatures, clips, grids)
assetarium-cli thumbs         # WebP thumbnails at 128 and 256 px (the app also renders on demand)
assetarium-cli classify       # rules: categories, kinds, tags; provisional where only a folder decided
assetarium-cli classify queue --sheets   # what the rules could not classify, as families with contact sheets
```

Optional, costs money, and needs your decision first: `classify llm prepare` writes the Haiku batch request offline and prints an estimate; `classify llm submit --max-usd <cap>` needs `ANTHROPIC_API_KEY` and a confirmed model ID (`--model`, default `claude-haiku-5-5` is unconfirmed).

## 5. Kits from the retiring asset-index

```powershell
assetarium-cli migrate asset-index "$GA\asset-index" --pack limezu-modern-exteriors --collection modernexteriors-win          # dry run: kits and unmatched list
assetarium-cli migrate asset-index "$GA\asset-index" --pack limezu-modern-exteriors --collection modernexteriors-win --apply
```

The source folder is never modified; retiring it is your call after you have looked at the result.

## 6. Use it

```powershell
just dev                                   # the desktop app on this catalog
assetarium-cli search knight -k model
assetarium-cli preview <id> <id> … -o sheet.png
claude mcp add assetarium -- assetarium-cli mcp --allow-import C:\Projects\<your-godot-project>
```

In a Godot project: `assetarium-cli init`, then `import <id>` (or let an agent use `import_assets`), commit `assets.toml`, `assets.lock` and `.gitignore`; a fresh clone runs `assetarium-cli sync`.

## Reset

`assetarium-cli scan --rebuild` rebuilds the index from the catalog. Deleting `%LOCALAPPDATA%\com.echozed.assetarium\` removes the index, caches, thumbnails and machine-local settings; the catalog repository is unaffected.
