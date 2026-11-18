# Phase 6 gate — QA-6, FE-6, then Eric's Windows checklist

**When:** WP-61…WP-64 and WP-70 merged. Exit evidence (plan §8 Phase 6): gallery, facets, 3D viewer with rotation, audio player, sheet slicer, drag-out; Iconarium-level scroll and search at 250k.

## QA-6 (container)

`just ci-core`, `just ci-ui`; bridge on a temp catalog of the staged sample with `analyze`, `thumbs` and `classify` done; `npm run screenshots` (`BACKEND=bridge`) — every state of §19.5.6 present and described; `scroll-perf.mjs` numbers vs §19.5.10; `/#/selftest` JSON; break attempts: bridge from another origin (CORS refused), `pack` URLs with each §3 probe, a thumb URL for a tombstoned asset, a 10 MB asset name in the mock, rapid query typing (no stale cards shown), catalog changed underneath (generation bump during scroll).

## QA-6 (VM)

The static build of `assetarium-bridge` against `$HOME/demo-v5` serves `GET /thumb` and `POST /api/search` (curl), each call < 180 s. (A browser on the VM is not assumed.)

## FE-6 focus

`pack`/`thumb` handlers and the bridge (loopback, origin, write gating), CSP, anything in the UI that turns a name into a URL or HTML, import through the app (allowed set = registered projects), settings file handling, event floods, thread pools and shutdown.

## Eric (Windows), after the gate: contract §19.8 W1–W12

The lead sends the checklist with the commit SHA and the quick-start; each item records pass / fail / note. The prototype is "done" when W1–W3, W5, W7 and W9 pass; others may become issues.
