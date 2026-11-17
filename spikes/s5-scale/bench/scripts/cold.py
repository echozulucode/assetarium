#!/usr/bin/env python3
"""Cold-open harness: new process per run -> first page of a `pump`-class query.
Reports wall time seen from outside (process spawn to exit), the bench's own timings and peak RSS
(ru_maxrss of the child). Page cache is NOT dropped (not permitted in the container): runs are WARM-cache.
usage: cold.py <s5-bench binary> <data dir> <level> <engine> [runs]"""
import json, resource, subprocess, sys, time, statistics

binary, data, level, engine = sys.argv[1:5]
runs = int(sys.argv[5]) if len(sys.argv) > 5 else 7
rows = []
for _ in range(runs):
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    t = time.perf_counter()
    out = subprocess.run([binary, "open", "--engine", engine, "--level", level, "--data", data, "--query", "pump"],
                         capture_output=True, text=True, check=True).stdout
    wall = (time.perf_counter() - t) * 1000
    r = json.loads(out.strip().splitlines()[-1])
    r["wall_ms"] = round(wall, 1)
    r["child_maxrss_mb"] = round(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 1024, 1)
    rows.append(r)
def med(k): return round(statistics.median(r[k] for r in rows), 1)
def mx(k): return round(max(r[k] for r in rows), 1)
print(json.dumps({"engine": engine, "level": level, "runs": runs, "wall_ms_median": med("wall_ms"), "wall_ms_max": mx("wall_ms"),
                  "open_ms_median": med("open_ms"), "order_ms_median": med("order_ms"), "first_page_ms_median": med("first_page_ms"),
                  "total_ms_median": med("total_ms"), "rss_peak_mb_max": mx("rss_peak_mb"), "child_maxrss_mb": mx("child_maxrss_mb"),
                  "hits": rows[0]["hits"], "total": rows[0]["total"]}))
