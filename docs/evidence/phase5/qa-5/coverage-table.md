# QA-5 coverage (classify at T 0.7; coverage = (final + classified) / classifiable units)

| pack (where run) | scope | assets | Rust coverage | residual units / families / sheets | WP-52 Python | verdict |
|---|---|---|---|---|---|---|
| LimeZu `ME_Theme_Sorter_16x16` (VM, `--rules limezu`, added from modernexteriors-win, others ignored) | 3,508 files | 3,508 (4 kind-only) | **70.92 %** (2,485/3,504; 227 provisional) | 1,019 / 134 / 6 | 71.40 % (3,490 units) | -0.48 pt; families 134 vs 110, sheets 6 vs 5 |
| LimeZu `Modern_Exteriors_Complete_Singles_16x16` (VM; three add levels tried: folder itself, `Modern_Exteriors_16x16`, root) | 3,479-3,484 | same | 62.8 % / 64.8 % / 64.8 % | 1,294 / 149 / 7 (folder); 1,226 / 143 / 6 (other two) | 71.40 % (singles) | different file set from the Python singles; level changes result by 2 pt |
| KayKit v6.1 subset (VM; Adventurers, Skeletons, Furniture Bits, Fantasy Weapons, Char. Animations, RPG Tools) | 1,953 files | 494 (44 kind-only) | **90.91 %** (193+216 / 450) | 41 / 41 / 2 | 82.44 % (full, 4,778 units) | NOT comparable (subset of role-rich packs); full collection NOT measured |
| KayKit staged sample (container) | 226 files | 103 | 76.7 % (70 final + 9 classified) | 24 / 24 / 1 | 82.44 % | sample only |
| Kenney 3D subset (VM; Platformer Kit + Survival Kit from `3D assets` level and from root level) | 1,194 files | 486 / 491 | 74.6 % (171+178 / 468) both levels | 119 / 61 / 3 | 48.03 % (all 45,775 units) | NOT comparable; full Kenney NOT measured |
| Kenney staged sample, added from root | 153 files | 100 | 62.0 % (62 final) | 38 / 37 / 2 | | |
| Kenney staged sample, added from `3D assets` | 153 files | 100 | 72.0 % (62 final + 10 classified) | 28 / 27 / 2 | | sub-pack level matters: +10 pt |

Full KayKit v6.1 (28,220 files) was not measured: pack add on the VM mount hashes about 2-3 files/s for KayKit (about 380 of 28,220 in four 150 s rounds); a detached loop does not survive between device_bash calls.
Full Kenney (87,138 files) not measured: the walk alone exceeded two 150 s rounds.
