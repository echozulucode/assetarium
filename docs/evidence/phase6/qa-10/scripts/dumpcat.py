#!/usr/bin/env python3
"""QA-10: one JSON object describing a catalog's machine-local state (index packs + meta, cache
analysis/thumbs/failures/claims/flags). usage: dumpcat.py CATDIR [section ...]"""
import sqlite3, sys, json, os
d = sys.argv[1]; base = f"{d}/xdg/com.echozed.assetarium"
sec = set(sys.argv[2:]) or {"packs", "meta", "analysis", "thumbs", "failures", "claims", "flags"}
ix = sqlite3.connect(f"file:{base}/index.sqlite3?mode=ro", uri=True)
ca = sqlite3.connect(f"file:{base}/cache.sqlite3?mode=ro", uri=True)
out = {}
if "packs" in sec: out["packs"] = {s: sig for s, sig in ix.execute("select slug, catalog_sig from packs order by slug")}
if "meta" in sec: out["meta"] = list(ix.execute("select epoch, generation from meta").fetchone())
out["index_user_version"] = ix.execute("pragma user_version").fetchone()[0]
out["cache_user_version"] = ca.execute("pragma user_version").fetchone()[0]
tabs = {r[0] for r in ca.execute("select name from sqlite_master where type='table'")}
out["cache_tables"] = sorted(tabs)
if "analysis" in sec:
    out["analysis"] = sorted(f"{b[3:11]} {a} v{v} {json.loads(j).get('status')}" for b, a, v, j in ca.execute("select blob, analyzer, version, json from analysis"))
if "thumbs" in sec:
    out["thumbs"] = sorted(f"{b[:20]} r{rv} s{s} {f}" for b, rv, s, f in ca.execute("select blob, renderer_version, size, file from thumbs"))
if "failures" in sec:
    out["failures"] = sorted(f"{k[:60]} r{rv} {r[:60]}" for k, rv, r in ca.execute("select key, renderer_version, reason from thumb_failures"))
if "claims" in sec and "analysis_claims" in tabs:
    out["claims"] = ca.execute("select count(*) from analysis_claims").fetchone()[0]
    out["claims_by_pack"] = dict(ca.execute("select slug, count(*) from analysis_claims group by slug"))
if "flags" in sec and "cache_flags" in tabs:
    out["flags"] = dict(ca.execute("select name, value from cache_flags"))
print(json.dumps(out, indent=1))
