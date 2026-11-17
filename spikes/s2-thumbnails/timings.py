#!/usr/bin/env python3 -I
"""Timing summary. Usage: timings.py <timings.csv>  -> markdown tables on stdout"""
import sys, csv, statistics, collections
rows = [r for r in csv.DictReader(open(sys.argv[1])) if r["status"] == "ok"]
def q(v, p):
    v = sorted(v); k = (len(v) - 1) * p; f = int(k); c = min(f + 1, len(v) - 1); return v[f] + (v[c] - v[f]) * (k - f)
phases = ["parse_ms", "render_ms", "enc_png_ms", "enc_webp_ll_ms", "enc_webp_q80_ms", "total_ms"]
def sel(renderer, mode, ss, pack=None): return [r for r in rows if r["renderer"] == renderer and r["mode"] == mode and r["ss"] == ss and (pack is None or r["pack"] == pack)]
print("| renderer | mode | ss | pack | n | " + " | ".join(p[:-3] + " med/p95/max" for p in phases) + " | wall med/p95 |")
print("|" + "---|" * (6 + len(phases)))
for ren in ("cpu", "three"):
    for mode in ("warm", "cold"):
        for ss in ("2", "1"):
            for pack in (None, "kaykit", "kenney"):
                s = sel(ren, mode, ss, pack)
                if not s: continue
                cells = []
                for p in phases:
                    v = [float(r[p]) for r in s if r[p]]
                    cells.append("%.1f/%.1f/%.1f" % (statistics.median(v), q(v, .95), max(v)) if v else "-")
                wall = [float(r["wall_ms"]) for r in s if r["wall_ms"]]
                print("| %s | %s | %s | %s | %d | %s | %s |" % (ren, mode, ss, pack or "all", len(s), " | ".join(cells), "%.0f/%.0f" % (statistics.median(wall), q(wall, .95)) if wall else "-"))
# warm excluding extra encoders (parse+render+png), and triangles
print()
for ren in ("cpu", "three"):
    for ss in ("2", "1"):
        s = sel(ren, "warm", ss)
        if not s: continue
        v = [float(r["parse_ms"]) + float(r["render_ms"]) + float(r["enc_png_ms"]) for r in s]
        v2 = [float(r["parse_ms"]) + float(r["render_ms"]) for r in s]
        print("%s warm ss%s: parse+render+png median %.1f p95 %.1f max %.1f ms; parse+render median %.1f p95 %.1f" % (ren, ss, statistics.median(v), q(v, .95), max(v), statistics.median(v2), q(v2, .95)))
s = sel("cpu", "warm", "2")
tr = [int(r["tris"]) for r in s]
print("triangles/model: median %d p95 %d max %d" % (statistics.median(tr), q(tr, .95), max(tr)))
for ren, ss in (("cpu", "2"), ("cpu", "1"), ("three", "2")):
    s = sel(ren, "warm", ss)
    if not s: continue
    v = [float(r["total_ms"]) for r in s]; per = statistics.mean(v)
    v1 = [float(r["parse_ms"]) + float(r["render_ms"]) + float(r["enc_png_ms"]) for r in s]
    print("%s ss%s 48-cell sheet projection: 1 thread %.2f s (all 3 encoders) / %.2f s (png only); 2 threads %.2f s / %.2f s  [mean/model %.1f ms]" % (ren, ss, 48 * per / 1000, 48 * statistics.mean(v1) / 1000, 48 * per / 2000, 48 * statistics.mean(v1) / 2000, per))
