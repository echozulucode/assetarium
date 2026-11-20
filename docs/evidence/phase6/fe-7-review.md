# FE-7: fresh-eyes review of WP-71, WP-72 and WP-73

Reviewer: fresh-eyes-reviewer (no build context). Date: 2026-11-20.
Target: `main` from the WP-71/72 freeze (2455586) through WP-73 (28da2b4), `git diff dc01cac..28da2b4 -- crates src`, read against contract v5 §19.24, §19.25 and §19.25.8 and the lead brief.

Method: read the diff, then ran hostile inputs that the WP-72 pathological set does not cover through a throw-away release-mode probe binary (`/tmp/fe7/probe`, path dependencies on `asset-analyze` and `asset-render`, deleted afterwards). The machine had 8 GB of RAM. Each measured number below comes from that probe; anything not measured is marked as not run.

Tests: `cargo test -p asset-analyze -p asset-render -p asset-catalog` passed on 28da2b4 (306 passed, 0 failed). The app, CLI and UI suites were not run here (the QA verifier runs them).

## Summary

| # | Sev | Area | One line |
|---|---|---|---|
| H1 | High | DXF analyzer and renderer | INSERT expansion multiplies an expensive entity. A 1.4 MB file hangs the analyzer and a 6 MB file hangs both (each over 60 s, killed) |
| H2 | High | 3DS parser | Empty `0x4100` chunks each clone the object name into a new `Mesh`. An 18 MB file peaks at 1.16 GB RSS (about 65x) |
| H3 | High | SVG renderer | A `data:` `<image>` reused through `<use>` is base64-decoded and PNG-decoded once per use. A 969 KB file was OOM-killed on 8 GB. 50 uses take 2.6 s |
| M1 | Medium | SWF renderer | No pixel budget. A 594-byte SWF takes 3.3 s at 256 px and more than 120 s at the 2048 view size |
| M2 | Medium | `thumb` protocol after WP-73 | An `io_error` or `refused` ERR placeholder, or a remembered failure later cleared by `--force`, is pinned `immutable` under the key's version |
| M3 | Medium | Licence detection | `cc0` is matched as a bare substring, so RTF hex and HTML colours (`#fcc0..`) in a commercial EULA suggest CC0-1.0, and the GUI pre-fills it |
| M4 | Medium | `get_cards` performance | Each card now opens the index (lock file, SQLite open, pragmas, query), plus `cache.sqlite3` for dependency formats. Up to 2,000 cards per call |
| L1 | Low | TMX parser | A `<data>` inside a `<layer>` that is not under `<map>`/`<group>` panics (index out of bounds). Caught, but `asset_analyze::deps` itself is unguarded |
| L2 | Low | TMX parser | The open-element stack is unbounded up to 5M tags. A 14.7 MB file peaks at 279 MB |
| L3 | Low | STL renderer | A large binary STL holds file, triangles, positions and indices at once, about 700 MB for 256 MiB (not run). The ASCII path checks the element cap after allocating |
| L4 | Low | Failure memory | Keyed by the render key only. A 1024/2048 view failure turns uncached thumbnail sizes into ERR |
| L5 | Low | Render key `rk:` | Sorted set of dependency blobs, not uri→blob pairs. Swapping the contents of two dependencies keeps the key (and its immutable URL) |
| L6 | Low | `warm_step` progress | `done` is computed before the throttle lock, so a pre-empted worker can emit a smaller `done` after a larger one |
| L7 | Low | `analyze_step` | Every worker is a spawned thread. If none spawns, the app's step loop spins with no progress until cancel |
| L8 | Low | 3DS viewer | The URL modifier matches by lowercase basename only, first entry wins. Same-named textures in two folders show the wrong one in the viewer |
| L9 | Low | `set_license` | The licence file is validated against a manifest read before the catalog lock is taken |
| L10 | Low | Licence evidence | Only `Cc` controls are removed. Bidi overrides (U+202A–E, U+2066–9) reach the GUI and CLI |

The three High findings break the §19.25.4 bar ("end failed or partial … within 2 s, no escaped panic, peak RSS < 512 MB") with small files. H1 also defeats cancel: §19.24.1 workers "always finish a claimed item", so a hung item makes app cancel, `--budget-secs` and exit 6 unreachable.

## High

### H1. DXF: INSERT expansion of a costly entity is unbounded (analyzer and renderer)

- **Where:** `crates/asset-analyze/src/parse/dxf.rs:343-370` (`emit`: the `MAX_POINTS` stop runs only `if self.keep`); `:570-600` (INSERT walks the block again for each copy); `:69` (`Ent::get` is a linear scan of the entity body, called about ten times per visit).
- **Scenario A (analyzer only):** block `B0` holds one LWPOLYLINE with 100,000 vertices. `B1..B5` each hold 10 INSERTs of the level below, and ENTITIES holds one INSERT of `B5`. The file is 1.4 MB. The `MAX_ENTITIES` count (1M) allows 10^5 polyline visits of 10^5 points each, about 10^10 transforms. Because `keep == false`, `MAX_POINTS` never stops it. Measured: `analyze("dxf")` was still running at 60 s (killed). `render_dxf` on the same file stops at `limit:points` in 0.31 s.
- **Scenario B (both):** `B0` holds one LINE whose body carries 1,000,000 junk `999` comment pairs, with the same 10x5 fan-out. The file is 6 MB. Each visit costs O(body) in `get()`, `color_of()` and `f(230)`, and emits only 2 points, so `MAX_POINTS` never triggers. Measured: both `analyze` and `render_dxf(…, 256)` were still running at 60 s.
- **Effect:** an `analyze` or `thumbs` worker, or a thumbnail-pool thread, never returns. App cancel waits for the claimed item, so a job never finishes. CLI `--budget-secs` checks its deadline only before a claim.
- **Fix:**
  1. Parse each entity once into a typed record (block entities memoized per block), so that a visit costs O(points), not O(pairs).
  2. Count work in both modes: points emitted plus pairs scanned, against one budget (for example 20M). Set `stopped = limit:work` and return `partial`.
  3. Apply the point cap when `keep == false` as well. Bounds may be taken from block-local extents transformed per INSERT, without re-walking the block.
  4. Add both files to the pathological set.

### H2. 3DS: empty TriMesh chunks amplify memory about 65 times

- **Where:** `crates/asset-analyze/src/parse/tds.rs:169-175`. Every `0x4100` inside an object pushes a `Mesh` with `object.clone()`. The number of meshes per object is not limited; `MAX_OBJECTS` counts `0x4000` only.
- **Scenario:** one `0x4000` object with a 255-byte name, followed by N six-byte `0x4100` chunks.
  - N = 1M (6 MB file): 391 MB peak RSS.
  - N = 3M (18 MB file): 1,165 MB peak RSS (analyzer).
  - `render_3ds` on the 6 MB file also peaked at 390 MB.
  - Linear growth puts a 256 MiB file (the analyzer's file cap) near 16 GB.
- **Effect, beyond the analyzer:**
  - `preview::prepare_mode` calls `asset_analyze::deps("3ds", …)` on the whole file when there is no analysis row (`preview/mod.rs:665`). This runs before the failure-memory check, so every thumbnail request for such an asset repeats the parse. If the analysis process was OOM-killed, no row is ever written.
  - Not run: the app's 3D viewer hands the same bytes to three.js `TDSLoader` (`src/viewers/model/parsers.ts`, `MAX_MESH_BYTES` 400 MB), which builds one Mesh per chunk in the WebView.
- **Fix:**
  - Count meshes in the whole file (for example ≤ 65,536, `limit:meshes`) and check the count before pushing.
  - Store the object index instead of cloning the name.
  - Skip a `0x4100` that has no `0x4110`.
  - In the app, show the 3D viewer only when the analysis facts are `ok`/`partial` and within the mesh and vertex caps; otherwise fall back to the thumbnail.

### H3. SVG: one data-URI image reused through `<use>` is decoded per use

- **Where:** `crates/asset-render/src/vector.rs:73-110`. `image_kind` checks each image alone (≤ 32 MiB, ≤ 16 Mpx). usvg calls `resolve_data` once per instantiation, with freshly base64-decoded bytes, and resvg decodes the PNG on every draw. The pre-scan (`svgscan.rs:14`, `MAX_USES` 20,000) counts `<use>` elements but not what they instantiate.
- **Scenario:** a 4000x4000 solid PNG (316 KB compressed) as `<defs><image id="i" href="data:image/png;base64,…"/></defs>`, followed by N `<use href="#i"/>`.
  - N = 1: 0.08 s, 67 MB.
  - N = 10: 0.52 s.
  - N = 50: 2.62 s, 82 MB, so about 50 ms and 0.3 MB retained per use.
  - N = 19,000 (969 KB file): the probe was SIGKILLed by the OOM killer on an 8 GB machine.
- **Effect:** a thumbnail job or the app's thumbnail pool takes the whole app down. The analyzer is not affected; it never renders.
- **Fix:**
  - Give the resolver a per-render budget (an `Arc<AtomicU64>` captured by the closure): total decoded data bytes ≤ 32 MiB, header pixels ≤ 64 Mpx, and at most 64 image instantiations. Beyond the budget, return `None`.
  - Have the pre-scan refuse files where `images_data * uses` exceeds a small bound.
  - Add the file to the pathological set.

## Medium

### M1. SWF: shapes are counted, pixels are not

- **Where:** `crates/asset-render/src/swf.rs:438-447` (`MAX_SHAPES_DRAWN` 20,000) and `:718` (`fill_path` at full output size).
- **Scenario:**
  - Content: a 400x400 px stage and one full-stage rectangle (alpha 128). Sprite 2 places it at 140 depths, sprite 3 places sprite 2 at 140 depths, and the stage places sprite 3. That is 19,600 draws, under the cap.
  - File size: 594 bytes.
  - Measured: 3.30 s at 256 px. At 2048 px (`VIEW_SIZES`, rendered on demand from the detail panel) it was still running at 120 s, and the extrapolation is about 200 s.
- **Effect:**
  - The §19.25.4 2 s bar is missed at thumbnail size.
  - A pool thread is blocked for minutes per view request, and a few such assets stall every thumbnail.
- **Fix:**
  - Budget the covered area. Before each fill, add the shape's transformed device-space bounds area, and stop with `limit:fill` beyond, for example, 64x the output pixels.
  - Keep the shape cap as well.

### M2. Non-remembered ERR placeholders, and failures later forgotten, are pinned `immutable`

- **Where:**
  - `crates/assetarium-app/src/protocol.rs:63-74` (`TRANSIENT_PROBLEMS` holds `unavailable`, `changed_on_disk` and `no_hash` only).
  - `crates/asset-catalog/src/preview/mod.rs:1196-1197` (`refused` and `io_error` are not remembered, because they may pass).
  - `protocol.rs:166-180`: `IMMUTABLE` is sent when `cacheable && v == token`.
  - Since WP-73 the token is `key_version(key)`, the same value as the card's `thumbVersion` (`commands.rs:978`).
- **Scenario:**
  1. On Windows, another program holds a texture or a model open with no sharing, or an antivirus scan locks it, while the grid requests the card. `ReadFail::Io` produces an ERR placeholder with problem `io_error`.
  2. That placeholder is cacheable, and `v` already equals the token on the first request, so it is served `max-age=31536000, immutable`.
  3. The lock goes away, but the URL never changes (same key), so the WebView shows ERR until its HTTP cache is cleared.

  The same happens when `assetarium-cli thumbs --force` clears a remembered failure and the render then succeeds: same key, same token, new bytes. The browser keeps the pinned ERR.
- **Why it is new:** before WP-73 the token hashed the bytes, and a card that had never been served carried an empty `v` (no-cache). Now the first-ever response can be pinned.
- **Fix:** have `serve()` return an explicit `cacheable` flag. It is true only for a stored render, a stored placeholder or a remembered failure, and `thumb_response` uses that flag instead of matching on problem names. For remembered failures, put the failure state into the URL token (for example `key_version(key) + "e"`), so that a later success changes the URL.

### M3. Licence detection: `cc0` matched as a substring

- **Where:** `crates/asset-catalog/src/license.rs:120-136`, `first_of(text, ["publicdomain/zero/1.0", "cc0", "creative commons zero"])` over lowercased text with whitespace collapsed.
- **Scenario:**
  - A commercial pack ships `EULA.rtf` with an embedded logo. RTF `\pict` hex data contains `…fcc0a1…` with high probability; any 3-hex-digit sequence appears about every 4 KB.
  - Or it ships `License.html` with CSS `color:#ccc0…`, `#fcc0cb` and similar.
  - Neither text contains `creativecommons.org/licenses/`, `attribution-` or `cc by`, so the file suggests CC0-1.0.
  - `AddPackDialog`, `PackLicenseDialog` and the CLI hint then pre-fill CC0-1.0 with the "detected from … — check" note.
  - A user who trusts the note records CC0 for a commercial pack, and `commitToRepo` may later be set to `allowed`.
  - Negations such as "this pack is not CC0" also match.
- **Fix:**
  - Match tokens on word boundaries (`(^|[^a-z0-9])cc0([^a-z0-9]|$)`), and for the bare token require `1.0` or `public domain` within about 40 characters.
  - Strip RTF control words and groups (`\pict`, `{\*…}`) and HTML tags, `<style>` and `<script>` before matching.
  - Give `rtf` and `html` files no suggestion unless the URL form matches.
  - Add tests with an RTF file containing hex data and an HTML file with colours.

### M4. `get_cards` runs a database open per card

- **Where:** `crates/assetarium-app/src/commands.rs:970-985` calls `thumbs.version()` per card, which runs `preview::thumb_version`, then `prepare_mode(…, false)`, then `reader.asset_rows`, then `db_asset` (`reader.rs:788`). That function opens and shared-locks the `.lock` file, opens a new SQLite connection with 4 pragmas and a `user_version` read, and runs `get_asset` (asset, reps, companions). For 3DS, TMX, TSX and MAT, `analysis_deps` then also opens `cache.sqlite3`, because no `cache::Session` is open on this path. `MAX_CARD_ROWS` is 2,000.
- **Effect:** before WP-73, cards were built from the in-memory snapshot. Now a 200-card scroll costs 200 to 400 file opens. On Windows with Defender scanning the lock file and the database, this is likely tens of milliseconds per scroll at best, and seconds for large row batches. Not measured here.
- **Command for the lead:** on the KayKit catalog, time `get_cards` for 200 and 2,000 rows through the bridge or a `wp73_app`-style test on 28da2b4 against 24a99ad.
- **Fix:**
  - Compute versions in one pass: one index connection and one `cache::Session` per `get_cards` call.
  - Better, derive the key for formats without dependencies from snapshot data (rep and companion hashes are in the index rows the snapshot already has), and consult the cache only for the four dependency formats.

## Low

- **L1. TMX `<data>` panic.**
  - Where: `crates/asset-analyze/src/parse/tiled.rs:518-522`. `li = m.layers.len().saturating_sub(1)` indexes an empty `layers`.
  - Input: `<map …><x><layer width="2" height="1"><data encoding="csv">1,1</data></layer></x></map>`.
  - Measured: `analyze` returns `failed: panic` with a backtrace on stderr. `asset_analyze::deps("tmx", …)` panics outward. Its only caller wraps it (`on_big_stack`), but the function is public and its doc implies it is safe.
  - Fix: take `m.layers.last_mut()` only when the `<layer>` start pushed a layer (track a flag), else ignore the `<data>`. Also run the body of `deps()` under `catch_unwind` as `analyze()` does.
- **L2. TMX open-element stack.**
  - Where: `tiled.rs:449`, `:598`. `open.push(t.name)` for every non-empty start tag; ends pop it.
  - Measured: a TMX of `<map …>` followed by 4.9M `<a>` (14.7 MB) peaked at 279 MB and ended `Ok` with no facts.
  - Bounded by `MAX_TAGS` and under the 512 MB bar, but 19x amplification, and up to 8 analyzer threads run at once.
  - Fix: cap depth (256, `limit:depth`), or keep a small enum instead of `String`.
- **L3. STL peak memory.**
  - Where: `crates/asset-render/src/mesh.rs:62-90` (binary: `tris` reserved, then `pos` and `idx` built while `tris` and the file bytes are still alive), and `crates/asset-analyze/src/parse/stl.rs:203` (ASCII: `tris` grows unbounded until `MAX_TRIANGLES`; the element check runs after parsing).
  - A 256 MiB binary STL (5.36M triangles) holds about 256 + 193 + 193 + 64 MB, roughly 700 MB.
  - Not run. Command: render a synthetic binary STL with n = 5,000,000 and read VmHWM.
  - Fix: parse straight into `pos`, drop `tris`, and cap triangles for thumbnail rendering (for example 2M; more cannot show at 512 px).
- **L4. Failure memory shared across sizes.**
  - Where: `preview/mod.rs:1136` (`failure_get(&p.key)`) and the `failure_put` below it. The key has no size.
  - Scenario: a TMX with many overlapping visible layers exceeds `MAX_SAMPLES` (256M) at 2048 but not at 256 (`tilemap.rs:261`). The view failure is remembered, and every not-yet-cached thumbnail size then serves ERR (and, per M2, may be pinned).
  - Fix: remember view-size failures under `view_cache_key(p, size)`, or let a view failure fall back to the largest cached thumbnail.
- **L5. `dep_key` loses the mapping.**
  - Where: `crates/asset-catalog/src/preview/source.rs:128`. The key is BLAKE3 of the sorted dependency blob set.
  - Scenario: a pack update swaps the contents of `tiles_a.png` and `tiles_b.png`, which are used by two tilesets of one TMX, or swaps the textures of two 3DS materials. The key stays the same, so the stale thumbnail and the `immutable` view URL stay too.
  - Fix: hash `(uri, blob)` pairs in request order, or with the URIs sorted.
- **L6. Non-monotone `warm_step` progress.**
  - Where: `preview/mod.rs:1646-1667`. `done` is computed by `fetch_add` before the throttle lock is taken.
  - A worker pre-empted for more than 100 ms between the two steps emits a smaller `done` after another worker emitted a larger one. §19.24.1 says `done` never decreases.
  - Fix: keep a shared `emitted: AtomicU64` with `fetch_max`, emitting only when the value grows, or emit from the calling thread only.
- **L7. `analyze_step` with no workers.**
  - Where: `crates/asset-catalog/src/analysis.rs:1062-1085`. Every worker comes from `Builder::spawn_scoped`, and a spawn failure is only logged.
  - If none starts (thread limit reached), the step returns with no progress, and `commands.rs` `analysis_job` loops until cancel.
  - Fix: run one worker on the calling thread, as `warm_step` does.
- **L8. 3DS viewer texture mapping by basename.**
  - Where: `src/viewers/model/parsers.ts:54-66` (first entry per lowercase basename wins).
  - Scenario: `a/wood.png` and `b/wood.png` are both resolved dependencies. The viewer shows the first for both, while the thumbnail is right. Only the display is wrong; the URL stays a pack URL.
  - Fix: include the requested relative path in the alias list and prefer an exact path match.
- **L9. `set_license` reads the manifest before the lock.**
  - Where: `crates/asset-catalog/src/ingest.rs:1344` (manifest read) against `:1398` (lock).
  - A pack update committing between them validates `file` against the previous release.
  - Fix: move the read under the lock.
- **L10. Licence evidence and bidi controls.**
  - Where: `license.rs:171`. `is_control()` removes `Cc` only.
  - The 160-character evidence from a pack file can carry U+202E and U+2066–2069, which reorder the text the GUI and CLI show next to a suggestion.
  - Fix: also drop `Cf` bidi controls (U+200E/F, U+202A–E, U+2066–9).

## Checked and found sound

| Area | What was checked |
|---|---|
| SVG pre-scan and usvg options | `<!ENTITY` anywhere, and any DOCTYPE internal subset, refused before usvg. Quotes respected. Every loop advances. Depth, element and `<use>` caps checked as counted. `resources_dir = None`. String hrefs resolve to nothing. Nested SVG `data:` images dropped (an unknown MIME goes through `guess_format`, which has no SVG). Image header checked before decode. `render_svg` under `catch_unwind`. The existing 10-level nested `<use>` bomb is in the WP-72 pathological set, which passed in this run (not timed separately) |
| SWF container | The `swf` 0.4.0 `decompress_swf` caps its output at the declared length (`take(body_len)`), and the declared length is ≤ 128 MiB. LZMA refused. The tag walker is iterative and linear in bytes. Sprite depth is pre-checked before the recursive crate reader is reached. Lossless buffers are allocated only after the per-bitmap and total pixel budget. `draw_char` removes the character while drawing it, so a sprite cannot recurse into itself |
| 3DS chunks | Iterative walk. `len >= 6` and `len <= parent_end - pos` (no underflow, because `pos + 6 <= end` holds first). Vertex and face counts checked against chunk bytes before allocating. Out-of-range faces dropped and counted. `texture_ref_ok` refuses `/`, `\` (UNC), drive letters, schemes and NUL |
| STL | Binary only when the size is exactly 84 + 50n. Triangle count checked before `reserve_exact`. Non-finite coordinates refused. ASCII loops capped at 1,024 vertices |
| DXF (other parts) | Pair reader: one look-ahead per blank line, so linear. MINSERT product checked with `saturating_mul`. INSERT depth ≤ 8. Self-insert ends at depth. Spline degree clamped and knot vector validated. Renderer pixel-step budget. Binary DXF gives header facts or a placeholder |
| Tiled (other parts) | DOCTYPE skipped and never expanded, only 5 entities decoded. Cell, total-cell, chunk, layer and tileset caps checked before decode. Inflate capped at `expect + 1`, then exact length required. zstd reported as unsupported. `ref_ok` and `join` keep leading `..` for the fetcher to judge |
| Unity MAT | 1 MiB and 100k-line caps. Property lists ≤ 512. Flow maps ≤ 16 pairs. GUID must be 32 hex digits and not all zeros |
| Catalog fetcher | Every dependency goes through `refs::resolve_target`: `\` is normalized, so `\\server` becomes `//…` and is refused; drive letters and schemes refused; `..` refused once it would leave the pack. Then a manifest lookup by `key()`, then a size and BLAKE3 check on read. Only manifest files are ever opened, so Windows trailing dots, ADS names and case cannot reach another file. `read_entry` refuses non-regular files before `open` (FIFO) |
| 8.3 rule | Applied only on `NotFound`, only in the source's own folder (`folder_of(joined) == folder_of(source)`), and only when `~N` exists. `ShortName::parse` follows the §19.25.8 pattern (no `0` prefix, ≤ 2 digits, extension ≤ 3). The render key uses the resolved blob. The viewer alias reuses the real file's `packPath` |
| Unity GUID `.meta` scan | Only for a `.mat` source. Only manifest `.meta` files, rank 0/1/2 folders, ≤ 512 files of ≤ 64 KiB, first 4 KiB scanned. The target is the `.meta` key minus `.meta`, and must be in the manifest. A transient read is not memoized |
| `pack` protocol and bridge | `mime_for_ext` still refuses svg, swf, tmx, tsx, mat and dxf (415). The bridge forwards to the same `serve_pack` and `serve_thumb`. View sizes are served only for `raster` assets (404 otherwise) and only at exactly 1024 or 2048. `nosniff` set |
| UI | No SVG, SWF, TMX, MAT or DXF bytes reach the WebView: the raster viewer uses `thumb` PNG URLs; the MAT table reads analysis facts as text (React escapes them, and there is a test with `<img onerror>`); TSX sheets show the resolved PNG through `pack` (an SVG tileset image would get 415). The 3DS URL modifier maps only to `viewer.files[].packPath` through `allowedUrl`, with everything else going to the 1x1 `data:` PNG, and uses `setResourcePath("")`. No `dangerouslySetInnerHTML` in the diff |
| DXF `-w2` view key | The views were never pinned before WP-73: the old token hashed bytes and never equalled `RasterViewDto.version`, so they were served no-cache. Old 1-px views are therefore not stuck in WebView caches |
| Job cursor | Deadline and cancel are checked before a claim. Claims are consecutive from `base`, so the processed set is a prefix and `next = min(claimed, len)`. Analyze progress is emitted from the receiving thread only (monotone). `analyze_finish` runs on cancel and on error. Rows are content-addressed, so concurrent jobs and generation moves cannot write a stale row. A missing file is `missing` once per job. CLI `analyze` and `warm` are plan, then one step, so `--budget-secs` and exit 6 keep their meaning |
| Rig relation | `exact` comes from the signature (`ai == bi`). `compatible` needs both sides complete, a strict subset, and ≥ max(2, ⌈n/2⌉). Missing lists are cut at 64 with a flag. Display names are cut at 128 characters with controls removed. Matches sort as the contract says. The table cache is keyed by (index, epoch, generation) and stored only if the generation did not move. Nothing is written |
| Licence (other parts) | Depth ≤ 1, `symlink_metadata` (links not followed), ≤ 32 candidates, 256 KiB read. Two rules in one file, or disagreeing files, give `ambiguous` and no pre-fill. `set_license` validates the id regex and requires a manifest file. A staged update with a stale `pack.yaml` is refused at apply (`apply.rs:471`) |
| Hidden formats | Exclusion is the hidden set minus the named formats; MCP `include_hidden_formats` empties it. Matching runs once. Hidden rows count only in the `format` facet. The cursor hash binds the set only when it is non-empty (CLI cursors unchanged). The UI's `facetCache` is cleared by `rerun()` after a save. Config entries are validated by regex, so the MCP note text is safe |
| MCP instructions | Built from flags. No absolute path and no allowed-folder name (`--allow-import <folder>` is a placeholder). The data sentence is last. Disabled tools stay out of `tools/list` |
| Identity | Ledger, manifest, grouping media and IDs are untouched. Index media and kind come from `formats::index_media_kind` only for ledger media `other` with a single table extension. The `+fmt2` marker forces one index rebuild. No write path reaches `packs/*/assets.ndjson` or manifests. `pack.yaml` is written only by `set_license`, under the lock |

## Not reviewed

- three.js `STLLoader` and `TDSLoader` on hostile bytes inside the WebView. Only the URL handling was checked. Run the H2 file and a 400 MB STL in the app viewer.
- MAT swatch shading math, TMX flip correctness, DXF bulge geometry (visual correctness, not safety).
- CLI `pack update` and `pack add` licence-hint text paths beyond the detection call, and the UI dialogs' layout.
- Mock backend (`src/api/mocklib/*`), app and CLI test code, and the WP-71U and WP-72U bridge screenshots.
- Windows-only behaviour (sharing violations, path length) was reasoned about, not run.

## Reproduction notes for the pathological set

The probe was deleted per the scratch rule. Each case is a few lines to rebuild:

- **H1a:** `BLOCK B0` with `LWPOLYLINE` and 100,000 × (`10`, `20`) pairs. `B1..B5` each with 10 × `INSERT` of the level below. `ENTITIES` with `INSERT B5`.
- **H1b:** the same, with `B0` = `LINE` + 1,000,000 × `999\nx` + `10/20/11/21`.
- **H2:** chunk `0x4D4D`, containing `0x3D3D`, containing `0x4000` with body = 255 × `O`, `NUL`, then N × `[00 41 06 00 00 00]`.
- **H3:** a 4000×4000 RGBA solid PNG as base64 in `<defs><image id="i" width="100" height="100" xlink:href="data:image/png;base64,…"/></defs>`, then N × `<use xlink:href="#i"/>`.
- **M1:** using the `swfgen` helpers in `asset-analyze/tests/fixtures/wp72/mod.rs`: shape 1 = 400x400 rectangle, sprite 2 = 140 × `place(1, d)`, sprite 3 = 140 × `place(2, d)`, stage = `place(3, 1)`, stage size 400x400.
- **L1:** the TMX literal given in L1.
- **L2:** `<map width="1" height="1" tilewidth="8" tileheight="8">` + 4.9M × `<a>`.
