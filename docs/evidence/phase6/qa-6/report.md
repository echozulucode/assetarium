# QA-6 report (commit 561ed5e, release bridge, temp catalog 207 assets + 250k synthetic)
See the lead's summary message for the full list. Key numbers:
- ci-core 636 passed / 0 failed; ci-ui 118 passed, 2 skipped, tsc clean.
- Selftest through bridge 12/12 (selftest-bridge-result.json). Pack probes 33/33 (pack-probes.txt).
- Mock 250k: search p95 306 ms (FAIL vs 150, accepted by 19.5.10 as mock bar), scroll 59.9 fps PASS, RSS 688 MB (FAIL vs 600, same decision).
- Bridge, 207-asset real catalog: search->first cards p50 88 / p95 140 ms; RSS 275 MB.
- Bridge, 250k synthetic catalog: server calls 20-60 ms; UI p50 220-320 ms, p95 389 ms .. 1464 ms over 6 runs (FAIL vs 150 ms); scroll 56.5-59.2 fps; RSS 284-328 MB.
- DEFECT D1 (high): list_folders always fails (app MAX_FOLDER_ASSETS 500 > core max 200): folder tree empty, uncaught pageerror.
- DEFECT D2 (medium): detail panel with a 100 KB name freezes ~20 s, 10 MB > 90 s; card-only 10 MB: 5.9 s paint, 1.2 GB RSS.
- DEFECT D3 (low): `BACKEND=bridge npm run screenshots` cannot work (setup step needs ?mock=empty; later steps use mock names).
- D4 (low, hardening): thumbPath does not encode card.id.
- D5 (cosmetic): Files list overlap name/size in detail for long names; font badge overlaps sample-text input.
Scripts in scripts/. Screenshots of commercial art are in /work/qa6-shots (outside repo).
