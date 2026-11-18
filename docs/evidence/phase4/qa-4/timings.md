# QA-4 timings (80ac981, release build; container 2 vCPU shared, VM static build)
| Step | Where | Result |
|---|---|---|
| just ci-core | container | exit 0, 26m36s wall (cold target), 60 suites, 519 passed, 0 failed |
| analyze patho (33 files) | container | 0.32 s, RSS 49.4 MB, exit 0, 22 failed-envelope, 0 panic |
| thumbs patho | container | 0.33 s, RSS 49.6 MB, exit 0 |
| preview 25 patho | container | 0.06 s |
| preview 48, cold thumbs cache | container (19 KayKit packs, 103 assets) | 0.95 s, RSS 75 MB |
| preview 48, warm | container | 0.11-0.18 s |
| MCP preview_assets 48 | container | ok, PNG 1,002,415 bytes in-line + structured content |
| VM pack add kaykit-adv (503 files) | VM | 7.2 s |
| VM pack add kenney-nature (1980 files) | VM | ~ <60 s, exit 0 |
| VM analyze cold | VM | 6.06 s, RSS 48.9 MB, 1389 blobs, 0 failed, exit 0 (single call) |
| VM analyze 2nd/3rd | VM | 13 ms / 10 ms, all cached |
| VM thumbs cold | VM | 21.3 s, RSS 97 MB, exit 0 (single call) |
| VM thumbs warm | VM | 0.45-0.48 s |
| VM preview 48 KayKit (first run) | VM | 0.19 s, 0.18 s, 0.19 s |
| VM preview 48 Kenney glb | VM | 0.17 s twice |
