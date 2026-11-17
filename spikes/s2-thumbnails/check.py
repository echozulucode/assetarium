#!/usr/bin/env python3 -I
"""WP-S2 acceptance checks. Usage: check.py <sample.json> <cpu> <three> <cpu_notex> <cpu_run2> > out/checks.csv
Rows: id,pack,stratum,renderer,check,value,threshold,result  (result: pass|fail|na). Summary on stderr."""
import sys, json, csv, os, math
import numpy as np
from PIL import Image
sample, cpu, three, notex, cpu2 = sys.argv[1:6]
models = json.load(open(sample))["models"]
rows = []
def add(m, ren, check, value, thr, ok):
    rows.append((m["id"], m["pack"], m["stratum"], ren, check, ("%.4f" % value) if isinstance(value, float) else value, thr, "na" if ok is None else ("pass" if ok else "fail")))
def meta(d, i):
    try: return json.load(open(os.path.join(d, "%03d.json" % i)))
    except Exception: return None
def img(d, i):
    p = os.path.join(d, "%03d.png" % i)
    return np.asarray(Image.open(p).convert("RGBA")).astype(np.float32) if os.path.exists(p) else None
def core(p):
    """PNG bytes without ancillary chunks (the sandbox may inject a C2PA caBX chunk after writing)."""
    import struct
    d = open(p, "rb").read(); q = 8; out = b""
    while q < len(d):
        n, = struct.unpack(">I", d[q:q + 4]); t = d[q + 4:q + 8]
        if t in (b"IHDR", b"IDAT", b"IEND"): out += d[q:q + 12 + n]
        q += 12 + n
    return out
def lum(rgb): return (0.2126 * rgb[..., 0] + 0.7152 * rgb[..., 1] + 0.0722 * rgb[..., 2]) / 255.0

per_model = {}
for m in models:
    i = m["id"]; ok_all = True
    imgs = {}
    for ren, d in (("cpu", cpu), ("three", three)):
        mt = meta(d, i); im = img(d, i)
        if mt is None or mt.get("status") != "ok" or im is None:
            add(m, ren, "robust", "placeholder:" + str((mt or {}).get("reason", "missing")).replace(",", ";"), "status=ok", False)
            for c in ("bounds", "silhouette", "framing", "luminance"): add(m, ren, c, "n/a", "", False)
            continue
        add(m, ren, "robust", "ok", "status=ok", True)
        mn, mx = np.array(mt["aabb_min"]), np.array(mt["aabb_max"]); ext = mx - mn
        add(m, ren, "bounds", float(np.linalg.norm(ext)), "finite, diag>0", bool(np.all(np.isfinite(ext)) and np.linalg.norm(ext) > 0))
        mask = im[..., 3] >= 128; imgs[ren] = (im, mask)
        cov = float(mask.mean()); add(m, ren, "silhouette", cov, "0.03..0.85", 0.03 <= cov <= 0.85)
        if mask.any():
            ys, xs = np.where(mask); x0, x1, y0, y1 = xs.min(), xs.max(), ys.min(), ys.max()
            edge = min(x0, y0, 255 - x1, 255 - y1); longest = max(x1 - x0 + 1, y1 - y0 + 1) / 256.0
            cxo = abs((x0 + x1 + 1) / 2 - 128) / 256.0; cyo = abs((y0 + y1 + 1) / 2 - 128) / 256.0
            add(m, ren, "framing", "edge=%d;longest=%.3f;off=%.3f/%.3f" % (edge, longest, cxo, cyo), "edge>=4;longest>=0.60;off<=0.10", bool(edge >= 4 and longest >= 0.60 and max(cxo, cyo) <= 0.10))
            L = float(lum(im[..., :3][mask]).mean()); add(m, ren, "luminance", L, "0.08..0.95", 0.08 <= L <= 0.95)
        else:
            add(m, ren, "framing", "empty", "", False); add(m, ren, "luminance", "empty", "", False)
    # texture on vs off (A' only)
    if "cpu" in imgs:
        a, mk = imgs["cpu"]; b = img(notex, i)
        if m["textured"] and b is not None:
            dlt = float(np.abs(a[..., :3][mk] - b[..., :3][mk]).mean()) if mk.any() else 0.0
            add(m, "cpu", "texture", dlt, ">=6 (of 255)", dlt >= 6.0)
        else: add(m, "cpu", "texture", "untextured" if not m["textured"] else "missing", "", None)
    # A' vs three.js
    if "cpu" in imgs and "three" in imgs:
        (a, ma), (b, mb) = imgs["cpu"], imgs["three"]
        inter = (ma & mb).sum(); union = (ma | mb).sum(); iou = float(inter / union) if union else 0.0
        add(m, "cpu_vs_three", "iou", iou, ">=0.95", iou >= 0.95)
        both = ma & mb
        cd = float(np.abs(a[..., :3][both] - b[..., :3][both]).mean()) if both.any() else 255.0
        add(m, "cpu_vs_three", "colour", cd, "<=12 (of 255)", cd <= 12.0)
    else:
        add(m, "cpu_vs_three", "iou", "n/a", ">=0.95", False); add(m, "cpu_vs_three", "colour", "n/a", "<=12", False)
    # determinism
    p1, p2 = os.path.join(cpu, "%03d.png" % i), os.path.join(cpu2, "%03d.png" % i)
    if os.path.exists(p1) and os.path.exists(p2): add(m, "cpu", "deterministic", "identical" if core(p1) == core(p2) else "differs", "IHDR+IDAT+IEND byte-identical", core(p1) == core(p2))
    else: add(m, "cpu", "deterministic", "missing", "", False)

w = csv.writer(sys.stdout, lineterminator="\n"); w.writerow(["id", "pack", "stratum", "renderer", "check", "value", "threshold", "result"]); w.writerows(rows)
# summary
import collections
cnt = collections.Counter((r[3], r[4], r[7]) for r in rows)
print("--- per-check counts (renderer, check, result)", file=sys.stderr)
for k in sorted(cnt): print(k, cnt[k], file=sys.stderr)
cpu_fail = collections.defaultdict(list)
for r in rows:
    if r[7] == "fail" and r[3] in ("cpu", "cpu_vs_three"): cpu_fail[r[0]].append(r[4])
print("A' models failing >=1 check (incl. vs-three):", len(cpu_fail), "of", len(models), file=sys.stderr)
cpu_only = {k: [c for c in v if c not in ("iou", "colour")] for k, v in cpu_fail.items()}
print("A' models failing >=1 own check (excl. vs-three):", sum(1 for v in cpu_only.values() if v), file=sys.stderr)
for k in sorted(cpu_fail): print(" ", k, models[k]["stratum"], os.path.basename(models[k]["path"]), cpu_fail[k], file=sys.stderr)
