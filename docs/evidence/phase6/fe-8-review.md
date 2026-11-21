# FE-8: fresh-eyes review of WP-76

Reviewer: fresh-eyes-reviewer (no build context). Date: 2026-11-21.
Target: `main` at f429b17, `git diff 3bbc3d0..f429b17 -- crates src`, read against contract v5 §19.26 (including §19.26.14), the WP-76 lead brief and FE-7.

Method:
- I read the diff.
- I ran hostile inputs through a throw-away release-mode probe (`/tmp/fe8/probe`, path dependencies on `asset-analyze`, `asset-render` and `asset-catalog`, target dir `/tmp/fe8-target`, both deleted afterwards). It reused the FBX writer from `examples/pathological/wp76_fbx_blend.rs` through `#[path]`, so no new writer code reached the repo.
- The ZWS file was made with Python's `lzma` (FORMAT_ALONE, re-headed as `ZWS`).
- The machine had 2 cores and 7 GB of RAM. A QA run shared it (load average about 4), so the times below are roughly twice what an idle machine would give. Memory figures (VmHWM) do not depend on load.
- Every number below comes from the probe. Anything I did not measure is marked as not run.

Tests: I did not run the test suites. The QA verifier was using the shared target dir (lesson 25), and the probe build alone took about 25 minutes on this machine.

## Summary

| # | Sev | Area | One line |
|---|---|---|---|
| H1 | High | FBX renderer | One geometry shared by many models transforms every vertex once per model. A 285 KB file took 88.7 s |
| H2 | High | FBX renderer (and the shared rasterizer) | The triangle cap does not bound fill cost. A 3,139-byte FBX with 100k triangles took 43 s, and a 94 KB file with 4M triangles was still running at 200 s |
| H3 | High | FBX textures | Decoded textures have no total budget. Embedded `Video` content: a 1.1 MB file peaked at 1.13 GB RSS (16 textures, about 64 MB each). The 64 MiB content cap allows about 900 |
| M1 | Medium | SWF ZWS and frames | LZMA throughput was gated on zeros. A literal-heavy ZWS of 110 MB (63 MB file) takes 7.9 s per decode. Each frame request decodes again, twice without an analysis row |
| M2 | Medium | Scrubber and thumbnail pool | Request limits exist only in the client. An aborted frame `<img>` does not cancel the pool render. The shown asset's frames sit in the `Visible` lane and are never dropped, so a slider drag queues dozens of renders ahead of grid thumbnails |
| M3 | Medium | CC0 guard v2 | Commercial EULAs that mention CC0 in a positive sentence still pre-fill CC0-1.0. Four realistic phrasings were confirmed |
| M4 | Medium | CC0 guard | Quadratic scan: a 261 KB `License.txt` of `a.io/cc0 ` tokens takes 6.0 s. Up to 32 candidates per pack |
| L1 | Low | Analysis marker | `blend` is missing from `ANALYZED_EXTS` and from the `count_cached_analysis` SQL list, which §19.26.3 says gain it |
| L2 | Low | Claims backfill | The backfill upsert can overwrite a fresher claim written by `analyze_finish` (a race at the switch). The pack then never reloads for that analysis |
| L3 | Low | Claims | Claims are never pruned for blobs a pack no longer has. After a cache clear, a stale claim re-joins when another pack re-analyzes the blob, and moves this pack's signature |
| L4 | Low | Card lookups | The background warm pass holds the shared index lock almost continuously (reopened every 2 s). An external `scan --rebuild`, or a job's rebuild, can wait for the whole pass. `analyze_finish`'s sync is not wrapped in `with_lookups_released` |
| L5 | Low | Card lookups | `try_versions` calls `index_for` twice. A `MAX_HOLD` reopen between the two calls can read rows and OBJ maps from different index files |
| L6 | Low | FBX node reader | A zlib array reserves `len` elements (up to 160 MB as `f64`) before the stream proves valid |
| L7 | Low | Scrubber | A frame that fails is marked failed for good, including transient 503s (`unavailable`, `dropped`). It is never retried while the viewer stays mounted |
| L8 | Low | CC0 guard v2 | Safe-direction false negatives beyond the documented one: `Attribution not required (CC0).` and `No rights reserved: CC0 1.0 Universal public domain dedication` |

The three High findings break the §19.25.4 bar ("2 s, no escaped panic, peak RSS < 512 MB") with small files. A thumbnail pool thread or a `thumbs` worker is blocked for minutes, or the process is OOM-killed (H3). FE-7's note still holds: a claimed item is always finished, so cancel cannot interrupt a hung one.

## High

### H1. FBX: shared geometry is transformed once per model, whole

- **Where:** `crates/asset-render/src/fbx.rs:1054-1083`. For every model, and every geometry connected to it, `pos` maps every vertex of the geometry through the model's matrix, whatever the polygon list uses.
  - The triangle pre-count (`:1021-1042`) counts triangles only.
  - The element budget (`:102`) is charged once per geometry, when it is decoded.
- **Scenario:**
  - The file has one `Geometry` with `Vertices` of 6.6M `d` elements, all zeros except one triangle. That is within the 20M budget, and zlib-compressed it is about 200 KB.
  - `PolygonVertexIndex` is `[0, 1, -3]`.
  - 1,000 `Model` nodes of type `Mesh` each have `C: "OO", geometry, model` and `C: "OO", model, 0`.
  - The file is 285 KB.
- **Measured:** `render_fbx` returned `ok` after 88.7 s, with 270 MB peak (1,000 triangles drawn).
  - 10 models with 1M vertices: 0.09 s. 100 models: 0.50 s. The cost is linear in models × vertices.
  - `MAX_MODELS` (100,000) and the 2M-node limit allow 100× more, which extrapolates to hours.
- **Fix:**
  1. Transform only the vertices the polygon list references: keep a per-geometry list of used indices, built once in `polygons()`, and remap.
  2. Or charge `verts.len() / 3` per (model, geometry) pair to a work budget (for example 20M vertex transforms per render) and fail with `Limit("FBX transform budget")`.
  3. Add the file to the pathological set.

### H2. Fill cost is unbounded: the triangle cap is not a time cap

- **Where:**
  - `crates/asset-render/src/fbx.rs:1038` caps triangles at 4M.
  - `crates/asset-render/src/raster.rs:549-578` (`render_best` → `render_scene` → `raster_tri`) has no sample or coverage budget. Compare SWF's paint budget (WP-74A) and TMX's `MAX_SAMPLES`.
- **Scenario:**
  - The file has 3 vertices and `PolygonVertexIndex` = `[0, 1, -3]` repeated *t* times.
  - Normals and UVs are `AllSame`/`Direct`, so the element budget is about 3t.
  - zlib turns the 12M-int index array into a few KB.
- **Measured:**
  - t = 100,000: a 3,139-byte file took 43.5 s (32 MB).
  - t = 4,000,000: a 94 KB file was killed by `timeout` at 200 s. Linear, that is about 30 minutes.
- **Memory, not run:** the build step's per-corner buffers at 4M triangles, plus the polygon list and the decoded index array, add up to about 550 MB, over the bar on their own. Command for the lead: run the 4M file with `/usr/bin/time -v`.
- **Scope:** the rasterizer is shared, so OBJ, 3DS, STL and glTF have the same gap. Those formats need about 7–8 bytes of file per triangle. FBX zlib arrays make it about 0.03 bytes per triangle, so FBX is the cheap way in.
- **Fix:**
  - In `raster.rs`, accumulate each triangle's clipped screen-space bounding-box area in samples, against a budget of a multiple of the output samples (for example 64× `size² · ss²`, clamped like SWF's 16M–96M). Past it, stop with `RenderError::Limit("fill budget")`.
  - Also lower the FBX triangle cap for thumbnails (1M is plenty at 512 px).
  - Add the 3 KB file to the pathological set.

### H3. FBX: decoded textures have no total budget (embedded or fetched)

- **Where:** `crates/asset-render/src/fbx.rs:947-1008`.
  - `decode_img` pushes every decoded texture into `sc.imgs`, which lives for the whole render.
  - The caps cover compressed bytes only: `MAX_CONTENT` 16 MiB per video and `MAX_CONTENT_TOTAL` 64 MiB (`:41-43`), `fetch_bytes ≤ max_fetch_bytes`, and 256 fetch calls.
  - The decoded size per image is capped at `max_texture_pixels` (16 Mpx = 64 MB RGBA), but the count of images is not.
- **Scenario:**
  - k triangles, each with its own material (`LayerElementMaterial` `ByPolygon`), texture (`OP … "DiffuseColor"`) and `Video` with `Content` = a 4000×4000 solid PNG (about 70 KB).
- **Measured:**
  - k = 4: a 279 KB file peaked at 380 MB.
  - k = 16: a 1.1 MB file peaked at 1,130 MB, in 2.3 s.
  - About 64 MB per texture. The content cap allows about 900 such PNGs, or about 57 GB: OOM. I did not run more than 16, to spare the shared machine.
- **Without embedded content:** fetch reaches the same total. Through the §19.26.2 final-component rule, `a/t.png`, `b/t.png`, … are distinct lookups that all resolve to one 70 KB file in the FBX's folder. That allows 256 decodes, about 16 GB. 3DS (`mesh.rs:204-216`) has the same pattern, but needs distinct names that resolve.
- **Fix:**
  - Give one render a decoded-pixel budget (for example 64 Mpx in all), and decode textures at reduced size (≤ 1024 px a side is plenty for a 512 px thumbnail; `image` can decode then resize, or reject over budget).
  - Memoize by resolved blob, not only by lookup string, and by content hash for embedded videos.
  - Apply the same budget in `mesh.rs` (3DS) and `model.rs` (OBJ/glTF).

## Medium

### M1. ZWS decode cost: gated on zeros, paid on every frame request

- **Where:**
  - `crates/asset-analyze/src/parse/swfraw.rs:21` (`ZWS_MAX_UNCOMPRESSED` 128 MiB; the WP-76A2 note says "128 MiB of zeros decode in ~0.6 s").
  - `swfraw::open` (`:70-79`) is called by `timeline()` (`asset-render/src/swf.rs:342`) and by every `render_swf_frame` (`:365`).
  - `PreviewService::frame` (`asset-catalog/src/preview/mod.rs:2065-2121`) calls `swf_timeline(…, may_read = true)` (`:1638`, which reads and decodes the file) and then `render_swf_frame` (which decodes again).
- **Scenario:** a ZWS whose body is 110 MB of bytes with 4 bits of entropy each (literal-heavy LZMA). The file is 63 MB, under `MAX_COMPRESSED`, and the declared length is under the cap.
- **Measured:**
  - `swf::timeline`: 7.86 s and 281 MB.
  - `render_swf_frame(…, 2, 512)`: 7.83 s (the decode dominates).
- **Effect:**
  - Every uncached frame of the scrubber costs about 8 s of a pool thread, about 16 s until a `swf` v2 row exists.
  - The thumbnail and each view size decode again.
  - The analyzer takes the same 8 s.
  - The 2 s bar is missed about 4×.
- **Fix:**
  - Gate on a literal-heavy stream, not zeros. Lower `ZWS_MAX_UNCOMPRESSED` toward the contract's floor (32 MiB) if the throughput does not hold.
  - Use the timeline that `frame()` already has (`t`) instead of a second `frame_count` decode inside `render_swf_frame`. Pass the frame count in, or split `render_buf` so that one `open` serves both.
  - Keep a one-entry LRU of the decoded `SwfBuf` per blob on the pool, so a scrub over 120 frames decodes once.
  - Add the file to the pathological set.

### M2. Scrubber request limits are client-side only; the pool never cancels

- **Where:**
  - `src/viewers/raster/scrubMath.ts:142-160` (`show` aborts the previous shown request) and `:222` (`im.src = ""`). The HTTP request has already been sent.
  - `crates/assetarium-app/src/protocol.rs` `serve_frame` hands it to `pool.request_frame` (`thumbs.rs:380-408`), which coalesces only identical keys.
  - The asset in the detail panel is always listed as visible (`AssetGrid.tsx:86-88`, `shownId`), so its frame requests get lane `Visible` and are never struck by `set_viewport`.
- **Scenario:** open a 120-sample SWF whose frames cost about 1 s each (the M1 file, or the WP-74A paint budget), at 1024 px (any viewport over 600 CSS px), and drag the slider end to end.
  - Each `seek` renders a new `show(i)`, and each one starts an `Image` load before it is aborted.
  - The pool receives one render per distinct frame passed. All of them run, on N = cores − 1 workers, in the same lane as the grid's visible thumbnails.
- **Not run:** the app. The client behaviour is in the code above; the count depends on how many `onChange` events React delivers during the drag.
- **Effect:**
  - Grid thumbnails wait behind up to 120 (240 across a size change) frame renders.
  - Results for frames nobody looks at are rendered and cached.
- **Fix (either):**
  - Give frames their own lowest-priority lane with "latest wins" per asset: when a frame request for (asset, size) arrives, drop pending, not-started frame requests of that asset beyond the newest 2, answering 503 `dropped`.
  - Or add a `cancel_frames(asset)` command that the `FrameQueue` calls on abort.

### M3. CC0 guard v2: positive mentions in commercial EULAs still suggest CC0

- **Where:** `crates/asset-catalog/src/license.rs:538-577`. A bare `cc0` counts unless it is negated within 6 words or sits in a foreign URL. The only rule-level blockers are CC BY markers. Nothing in a commercial EULA blocks the suggestion.
- **Measured** (`detect` on a folder with `License.txt`): every one of these suggested `CC0-1.0`, not ambiguous.
  1. `END USER LICENSE AGREEMENT\nUnlike our free CC0 packs, this pack is sold under a commercial licence. All rights reserved. Redistribution is prohibited.`
  2. `… Our other packs are CC0. This pack is licensed for use in a single game only. All rights reserved.`
  3. `… Looking for CC0 assets? Visit our website. This licence is non-transferable and redistribution is prohibited. All rights reserved.`
  4. `… These assets are provided without a CC0 dedication; all rights reserved.`
- **Effect:** the harm FE-7 M3 described. `AddPackDialog` and `PackLicenseDialog` pre-fill CC0-1.0 for a commercial pack, with the "detected from … — check" note.
- **Fix** (keeps every frozen positive of §19.26.10; none contains these words):
  - Unless the file has the `publicdomain/zero/` deed URL, no CC0 suggestion (or `ambiguous`) when the text has `all rights reserved`, `end user licen`, `commercial licen`, `proprietary` or `non-transferable`.
  - Add `without`, `unlike`, `except`, `nor` and `neither` to `NEGATIONS`.
  - Add the four texts above to the must-not table.

### M4. CC0 guard: quadratic scan on hostile licence text

- **Where:** `license.rs:447-470`. `sentence_start` walks back from each match to the last sentence end, so it is O(position) per match. `cc0_at` (`:538`) calls `negated` for every `cc0` word until one counts.
- **Scenario:** `License.txt` = `a.io/cc0 ` × 29,000 (261 KB, under the 256 KiB read, no sentence end). Every match is in a scheme-less foreign URL (new in v2; `www.` tokens did the same in v1), so all 29k matches are tried, each scanning back to the start.
- **Measured:** `detect` took 6.04 s for that one file. With 32 candidates at depth ≤ 1, a pack add or the licence dialog can stall for minutes.
- **Fix:**
  - Compute the sentence starts once (one forward pass, a sorted vector, binary search), and take the last 6 words with a bounded backward scan.
  - Check `in_foreign_url` (bounded by the token) before `negated`.
  - Stop after, for example, 1,000 non-counting matches.

## Low

- **L1. `blend` missing from the analysis marker lists.**
  - Where: `crates/asset-core/src/index/build.rs:327-332` (`ANALYZED_EXTS`) and `:468` (the SQL `f.ext IN (…)`). §19.26.3: "`ANALYZED_EXTS` and the `count_cached_analysis` extension list gain `blend`."
  - Effect today: blend rows never move a signature or reach index rows; `analyze_finish` writes claims for them that are never read. This is harmless while blend has no index facts, but it diverges from the contract silently.
  - Fix: add `blend` to both lists (consistently, or every pack with a blend row reloads on every sync), or amend the contract.
- **L2. Backfill can regress a fresher claim.**
  - Where: `crates/asset-core/src/index/schema.rs:339-376` (`UPSERT_CLAIM_TAIL` updates whenever the values differ) and `build.rs` `finish_claims`.
  - Sequence:
    1. The first sync after the upgrade (backfill) reads row R as (v1, t1).
    2. An analysis job rewrites R as (v2, t2) and `claim_analysis` records (v2, t2) for pack P.
    3. The sync commits, then `put_claim_rows` writes (v1, t1) back and sets `claims = 'v1'`.
    4. The job's own sync, if it starts after step 3, is in claimed mode: P's marker equals the stored signature, so P never reloads, and its index facts stay on v1.
  - A pack that fails to load keeps the cache in backfill mode, and the race is reopened on every sync.
  - Fix: for backfill rows, use `ON CONFLICT … DO UPDATE … WHERE excluded.created_at > analysis_claims.created_at` (or `DO NOTHING`).
- **L3. Claims accumulate and can re-join.**
  - Claims are deleted only for removed packs, so every pack update leaves the old release's claims behind.
  - If `analysis` rows are deleted (cache clear) and pack Q later re-analyzes a shared blob, P's stale claim joins the new row again and moves P's signature. That is the issue-34 effect, in this edge case.
  - Fix: in `finish_claims`, delete each synced pack's claims whose blob is not in B(P). Optionally delete claims whose row is gone.
- **L4. The warm pass can starve an exclusive locker.**
  - Where: `crates/assetarium-app/src/commands.rs:773-820`. Batches are followed by a sleep equal to the batch time, under `LOOKUP_IDLE` (1 s), so `release_idle_lookups` never fires during the pass. `VersionLookup::index_for` (`preview/mod.rs:673-690`) drops the session and reopens it at once every `MAX_HOLD`.
  - With `fg` also in use, the lock count may never reach zero. As far as I know, neither flock nor LockFileEx queues an exclusive waiter ahead of new shared locks (not verified).
  - `analysis_job` calls `analyze_finish` → `sync_index` without `with_lookups_released` (`commands.rs:2341-2345`).
  - Not run. Command for the lead: on a large catalog, start `assetarium-cli scan --rebuild` while the app's warm pass runs, and time the rebuild's wait.
  - Fix: release `bg` after each batch (it is not latency-critical), and wrap job-end syncs in `with_lookups_released`.
- **L5. Two index sessions in one versions call.**
  - Where: `preview/mod.rs` `try_versions`. `index_for` is called for `asset_rows_many`, then again for `unresolved_obj_maps`. If `MAX_HOLD` expires in between and a waiting rebuild wins the lock, OBJ maps come from the new file.
  - The wrong `Known` is remembered for the old snapshot until the snapshot moves: transient.
  - Fix: take the session once per call.
- **L6. Reserving before the zlib stream is valid.**
  - Where: `crates/asset-analyze/src/parse/fbxnode.rs:714`. `Vec::with_capacity(a.len)` happens after the ratio check, but before a single byte inflates.
  - With kind `b`, decoded as `f64`, an 18 KB garbage payload reserves 160 MB. Untouched pages cost no RSS on Linux; Windows commits them.
  - The element budget bounds the total, so this is Low.
  - Fix: start at `min(len, 1 << 20)` and grow.
- **L7. Failed frames are never retried.**
  - Where: `src/viewers/raster/scrubMath.ts:150` (`if (this.states.has(i)) return`) and `settle`.
  - A 503 (`unavailable` while the session reopens, `dropped`) marks the tick red and keeps the previous picture, for good, until the viewer remounts.
  - Fix: forget `failed` for 503 or network errors after a delay, or on the next `show(i)`.
- **L8. CC0 false negatives (safe direction).**
  - `Attribution not required (CC0).` and `No rights reserved: CC0 1.0 Universal public domain dedication` suggest nothing (measured). The second is the standard CC0 tagline.
  - Fix: exempt `rights reserved` and `required` when the negation word directly precedes them (`no rights reserved`, `not required`), or document both as accepted false negatives next to the one in §19.26.10.

## Checked and found sound

| Area | What was checked |
|---|---|
| FBX node reader (binary) | Iterative walk with an explicit stack. `end < props_start`, `end > cend` and `props_end > end` checked before use, so every step advances. Depth checked before push. Node count limit. A null record pops. Property reads bounded by `end` and by `max`. Array headers: `enc` ∈ {0, 1}, data within the record, `len·elem ≤ clen·1100 + 64` for zlib. `len·elem` cannot overflow (u32 × 8). `nprops` is only an upper bound on reads |
| FBX node reader (ASCII) | Linear in lines. `a:` payload lines are never tokenized by the walk. `ascii_payload` scans only the payload that directly follows its own node line (a following node line or a non-`a` first line returns empty), so a payload is scanned at most `read(max)` times by one node. Decoding allocates `min(len, text/2 + 1)` and errors on more numbers than `*N` |
| FBX array decode | Raw: exact length and `clen == len·elem`. Zlib: `take(n + 1)`, exactly n bytes required, partial elements carried across reads. Element budget charged before decode and shared across the file. `i32` narrowing refuses out-of-range values |
| FBX graph | `parent` is first-wins. The chain is capped at 256, `seen` detects cycles, and cut chains are not memoized. With 10,000 leaves under a 300-deep chain, the time was 3.9 s against 3.1 s at depth 250 (the difference is the unmemoized walk). The time itself is fill (H2). Lookups by id in `build` use only keys that `links()` checked |
| FBX transforms | Every P70 vector must be finite. Non-finite results end in `raster::aabb` "non-finite position" (`raster.rs:207`), not a panic or a hang. `d_normal` tolerates singular matrices |
| FBX fetch and keys | `fetch` is called only for lookups in the facts-equivalent `allowed` set (≤ 512 pairs, names ≤ 128 chars), with NUL refused, ≤ 256 calls. The facts collector and the renderer build `lookup` the same way (`texture_name`, first `(relative, file)` pair). Resolution: `resolve_dep` → `resolve_path` (joined, then 8.3 in the source folder). Then, for `.fbx` sources only, the final component (`.` and `..` refused, `last == text` skipped) through the same `resolve_path`. Every attempt ends in a manifest lookup by key with a size and BLAKE3 check, so absolute paths, `..`, `C:x` (drive-relative) and `%2e%2e` (AsIs, literal) cannot read outside the pack's manifest files |
| `.blend` | Header forms exactly as §19.26.3. BHead length < 0 stops. Skips are streamed through a 64 KB `BufReader`. `Capped` stops at 256 MiB (facts) or 64 MiB (thumbnail) and records cap, failure or short read. TEST: 1 ≤ w, h ≤ 1024 and `len == 8 + 4wh` checked before the 4 MB allocation. zstd: window ≤ 64 MiB per frame, skippable frames ≤ 1 MiB, frames in sequence, "no progress" is an error. gzip: one member. Block-code map ≤ 64. The renderer runs under `on_big_stack` (catch_unwind) in `render_source`. `CREATE TABLE IF NOT EXISTS` on an existing table takes no write lock (checked with SQLite 3.53: succeeds while another connection holds `BEGIN IMMEDIATE`) |
| SWF frames | Top-level tags ≤ 200,000 per request. Sprite definitions and replays are charged to one 2M step budget, including the `(sprite, frame)` list cache. Nesting is checked by `sprite_depth` before `sprite_def`. `active` prevents self-draw. Morph interpolation clamps with `lerp_i`. The paint budget is per frame. `frame > N` is refused. Frame 0 gives 404. `ZWS`: `UseProvided(declared − 8)`, `memlimit`, and a writer that errors past the cap; blocks are released as read; `swf` is built without `lzma` |
| TMX projections | `cell_box` runs in i128 and is clamped to ±2^62. Box sizes are ≤ 1.5 × u32, so `bx + bw` cannot overflow i64. Chunk x/y clamped to ±2^40. `hexsidelength` clamped. `map_rect` reads only the extreme rows and columns. Map side ≤ 2^24 before any allocation. Draw samples ≤ 256M. Sorting is per layer (≤ 4,194,304 cells), radix when ranges fit. Measured: an 88 KB infinite orthogonal TMX with 4 layers × 2 chunks of 2048×1024 took 4.0 s and 283 MB peak under load (about 2 s idle); QA should time `hex_16m_cells.tmx` on the reference machine |
| Binary DXF | Sentinel and width detection exactly as §19.26.7. Every `take` is bounds-checked. Strings need a NUL within 65,536 bytes. Codes outside the table are refused. ≤ 2M pairs, arena ≤ 64 MiB (checked after each value, overshoot ≤ 128 KB). `{}` formatting of 1e308 gives 309 characters, but the arena cap still holds |
| `thumb` frames | `f` accepted only at exactly 512 or 1024, ≤ 9 digits. `frame_source` needs a `raster` SWF that is not tombstoned. `cached_frame` never reads asset files and answers `Ok(None)` without a v2 row. Cache file `{h}-r{rv}-s{size}-f{frame}.png` cannot collide with thumbnails (`-s{size}.{ext}`) or DXF views (`-w2`). Row key `#f`, failure key `#swf2#f…@size`, so a failure is remembered per frame and size. `frame_err` is not cacheable, so `ERR` is never pinned. A rendered frame is pinned only when `v` equals `key_version(render key)`, and that key fixes the bytes per (frame, size). `serve_frame` does not touch card tokens. The bridge forwards the query unchanged. The Tauri handler runs on `spawn_blocking` |
| Card lookups | `HeldIndex` drops the connection before the lock (field order). Reopen on path, epoch or `MAX_HOLD`. An error releases both. `with_lookups_released` covers app refreshes and the admin sync. `release_idle_lookups` uses `try_lock` and never blocks the refresher. A rebuild's rename waits for the exclusive lock, so on Windows it never meets an open reader. The memo keeps `Known` and `Pending` per (epoch, generation) and asks `Unknown` again. A stale `Known` can only produce a `no-cache` response (token mismatch), never a wrongly pinned one |
| Claims | Created `IF NOT EXISTS`; `user_version` unchanged. Claimed mode filters by B(P) and an existing row. Backfill values equal the old marker, so stored signatures are unchanged at the switch. `complete` is false on any load or apply error (incremental and rebuild). Removed packs' claims are deleted (incremental `removed`; rebuild `claimed_slugs − slugs`). Cancel still runs `analyze_finish`, which claims what was found current at plan time plus what was written. `--force` on pb claims only pb's selection |
| CC0 v2 | The must and must-not tables of §19.26.10 are covered by `cc0_guard_v2`. `host_before` needs ≥ 2 labels and a TLD of 2–24 lowercase letters. The strong deed URL is never negated (as specified). Markup files still need the URL, the phrase or `public domain` |
| UI | The raster viewer requests no still render when a timeline is playable, and loads only `frameUrl` (`thumb`). `<img onError>` does not fail the viewer for frames. The OBJ alias resolver maps only to `packUrl(entry)` of a listed file, and the guard still runs on its result; `..` normalization by `new URL` can only map to a listed file. FBX texture wait: `pendingLoads` counts manager items and is bounded by `textureWaitMs`. The reset label and `DEFAULT_HIDDEN_FORMATS` match §19.26.1/§19.26.14 |

## Not reviewed

- three.js `FBXLoader` on the H1, H2 and H3 files inside the WebView (only the URL guard was checked). Load `tris4m.fbx` and the 16-texture file in the app's 3D viewer.
- The visual correctness of the TMX projections, the morph interpolation and FBX skinning.
- The mock backend, the UI tests and the 76U bridge screenshots.
- MCP and CLI text beyond the line-7 diff.
- Windows-only behaviour (LockFileEx fairness, commit charge) was reasoned about, not run.

## Reproduction notes

The probe was deleted per the scratch rule. Each case is short with `fbxw` (`examples/pathological/wp76_fbx_blend.rs`):

- **H1:** `Objects`: `Geometry(1, Mesh)` with `Vertices` = `ArrD` of 6.6M×3 zeros (with `v[3] = v[7] = 1`) and `PolygonVertexIndex` = `[0, 1, -3]`; then 1,000 × `Model(1000+m, "Mesh")`. `Connections`: per model, `OO m 0` and `OO 1 m`. `binary(7400, zlib = true)`.
- **H2:** as H1 with 3 vertices and `PolygonVertexIndex` = `[0, 1, -3]` × t; `LayerElementNormal` and `LayerElementUV` with `AllSame`/`Direct` (`[0, 0, 1]`, `[0, 0]`); t = 100,000 (3,139 bytes) or 4,000,000 (94 KB).
- **H3:** k triangles with `LayerElementMaterial` `ByPolygon`/`IndexToDirect` `[0..k)`. Per i: `Material(100+i)`, `Texture(100000+i)` with `RelativeFilename "t{i}.png"`, `Video(200000+i)` with `Content` = R(4000×4000 solid RGBA PNG). Connections `OO mat model`, `OP tex mat "DiffuseColor"`, `OO video tex`.
- **M1:** a Python script. Body = RECT(0, 8000, 0, 8000) + rate 12 + 2 frames + tag 77 (long form) holding `bytes(x & 0x0F for x in os.urandom(110_000_000))` + ShowFrame×2 + End. Then `lzma.compress(body, format=lzma.FORMAT_ALONE, preset=0)`, and the file = `ZWS` + 13 + u32(8 + len(body)) + u32(len(stream)) + props (5 bytes) + stream (the bytes after the 13-byte alone header). 63 MB.
- **M3:** the four texts above as `License.txt`.
- **M4:** `"a.io/cc0 " * 29000` as `License.txt`.
