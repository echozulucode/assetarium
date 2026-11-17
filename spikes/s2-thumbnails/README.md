# Spike S2: headless 3D thumbnails

Work package: `work-package.md`. Result: `report.md`. All measurements are "container, CPU, no GPU" (2 vCPU).

Pipeline (paths relative to this directory):

1. VM: `python3 select.py "$HOME/mnt/game-assets" out/` writes `out/sample.json` and `out/stage-list-NN.txt`.
2. Stage the listed files into the container (`/mnt/user-data/uploads/game-assets/...`).
3. A': `cd render-cpu && CARGO_TARGET_DIR=/tmp/s2-target cargo build --release` (the outputs mount is noexec). Then
   `render-cpu --sample out/sample.json --root <staged root> --out work/cpu --timings out/timings.csv --mode warm|cold [--ss 1] [--notex] [--fit-verts] [--iters 1 --discard 0]`.
4. B-emu: copy `render-three/` to a normal directory (the mount has no symlinks), `npm ci`, then
   `node render.mjs --sample out/sample.json --cpu work/cpu --out work/three --timings out/timings.csv --mode warm|cold`.
   The camera for each model is read from A''s `work/cpu/NNN.json` so both renderers use identical view and projection.
5. `python3 -I check.py out/sample.json work/cpu work/three work/cpu-notex work/cpu2 > out/checks.csv`
6. `python3 -I sheet.py out/sample.json work/cpu work/three out/checks.csv sheet`; `python3 -I timings.py out/timings.csv`.

Model files, textures and per-model thumbnails are not in the repository (`work/` is ignored).
