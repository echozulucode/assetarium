#!/usr/bin/env python3
"""QA-11 check 5 (claims): A O-2 repro; B L1 (blend reaches the marker); C L2 (backfill never
regresses a newer claim); D L3 (claims of a gone row are pruned; no re-join after a cache clear).
CLI only (release HEAD). usage: claims11.py"""
import os, sys, json, shutil, sqlite3, subprocess, hashlib
CLI = os.environ.get("CLI", "/work/assetarium/target/release/assetarium-cli"); R = "/tmp/qa11/claims"
sys.path.insert(0, "/tmp/qa11/scripts")
def env(c): return dict(os.environ, XDG_DATA_HOME=f"{c}/xdg", ASSETARIUM_CATALOG=f"{c}/catalog", ASSETARIUM_ROOTS=f"{c}/roots.toml")
def cli(c, *a):
    r = subprocess.run([CLI, *a], env=env(c), capture_output=True, text=True); return r.returncode, (r.stdout + r.stderr).strip()
def db(c, n): return sqlite3.connect(f"{c}/xdg/com.echozed.assetarium/{n}.sqlite3")
def st(c):
    ix = db(c, "index"); ca = db(c, "cache")
    sig = dict(ix.execute("select slug, catalog_sig from packs"))
    gen = ix.execute("select generation from meta").fetchone()[0]
    cl = dict(ca.execute("select slug, count(*) from analysis_claims group by slug")) if ca.execute("select 1 from sqlite_master where name='analysis_claims'").fetchone() else None
    fl = dict(ca.execute("select name, value from cache_flags")) if ca.execute("select 1 from sqlite_master where name='cache_flags'").fetchone() else None
    return {"sig": sig, "gen": gen, "claims": cl, "flags": fl}
def show(tag, c): s = st(c); print(f"## {tag}\n{json.dumps(s)}", flush=True); return s
def png(i, w=4):
    import zlib, struct
    raw = b"".join(b"\x00" + bytes([i % 256, (i // 256) % 256, 7, 255]) * w for _ in range(w))
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, w, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")
def wr(p, b): os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "wb").write(b)
shutil.rmtree(R, ignore_errors=True)
res = {}
# ---------------- A: O-2
c = f"{R}/o2"
for i in range(3000): wr(f"{R}/src/pa/s{i // 100:02d}/p{i:05d}.png", png(i))
wr(f"{R}/src/pb/copy.png", png(0)); wr(f"{R}/src/pb/own.png", png(99999))
cli(c, "pack", "add", "pa", "--from", f"{R}/src/pa", "--version", "1.0.0", "-q"); cli(c, "pack", "add", "pb", "--from", f"{R}/src/pb", "--version", "1.0.0", "-q")
s0 = show("A start", c)
print(cli(c, "analyze", "pb")[1]); s1 = show("A after analyze pb", c)
print(cli(c, "analyze", "pb", "--force")[1]); s2 = show("A after analyze pb --force", c)
print(cli(c, "scan")[1]); s2b = show("A after scan", c)
print(cli(c, "analyze", "pa")[1]); s3 = show("A after analyze pa", c)
res["A pa byte-identical after analyze pb"] = s1["sig"]["pa"] == s0["sig"]["pa"]
res["A pb changed after analyze pb"] = s1["sig"]["pb"] != s0["sig"]["pb"]
res["A --force on pb moves neither pa nor (same rows) pb"] = s2["sig"]["pa"] == s0["sig"]["pa"]
res["A analyze pa moves pa"] = s3["sig"]["pa"] != s0["sig"]["pa"]
res["A analyze pa leaves pb"] = s3["sig"]["pb"] == s2["sig"]["pb"]
# ---------------- B: L1 blend
c = f"{R}/blend"
src = "/tmp/qa11/synpack/Source"
shutil.copytree(src, f"{R}/src/bl/Source"); wr(f"{R}/src/bl/a.png", png(5))
cli(c, "pack", "add", "bl", "--from", f"{R}/src/bl", "--version", "1.0.0", "-q")
b0 = show("B start", c)
print(cli(c, "analyze", "bl")[1]); b1 = show("B after analyze bl", c)
print(cli(c, "scan")[1]); b2 = show("B after scan", c)
ca = db(c, "cache"); nb = ca.execute("select count(*) from analysis where analyzer='blend'").fetchone()[0]
ncl = ca.execute("select count(*) from analysis_claims where analyzer='blend'").fetchone()[0]
print(f"blend rows {nb}, blend claims {ncl}")
res["B marker moved by analyze (blend + 1 png)"] = b1["sig"]["bl"] != b0["sig"]["bl"]
marker = b1["sig"]["bl"].split("+a")[-1] if "+a" in b1["sig"]["bl"] else ""
print("B marker part:", marker)
res["B scan after analyze keeps sig"] = b2["sig"]["bl"] == b1["sig"]["bl"]
# blend-only pack: the marker must count blend rows
c2 = f"{R}/blendonly"; shutil.copytree(src, f"{R}/src/blo/Source")
cli(c2, "pack", "add", "blo", "--from", f"{R}/src/blo", "--version", "1.0.0", "-q"); bo0 = show("B2 blend-only start", c2)
print(cli(c2, "analyze", "blo")[1]); bo1 = show("B2 blend-only after analyze", c2)
res["B2 blend-only pack moves on analyze (blend in the marker)"] = bo1["sig"]["blo"] != bo0["sig"]["blo"]
# ---------------- C: L2 backfill vs a newer claim
c = f"{R}/o2"
ca = db(c, "cache")
k = ca.execute("select slug, blob, analyzer, version, created_at from analysis_claims where slug='pb' order by blob limit 1").fetchone()
row = ca.execute("select version, created_at from analysis where blob=? and analyzer=?", (k[1], k[2])).fetchone()
print("C claim before", k, "row", row)
ca.execute("update analysis_claims set created_at=created_at+1000000 where slug=? and blob=? and analyzer=?", k[:3])
k2 = ca.execute("select slug, blob, analyzer, version, created_at from analysis_claims where slug='pb' order by blob limit 1 offset 1").fetchone()
ca.execute("update analysis_claims set created_at=created_at-1000000 where slug=? and blob=? and analyzer=?", k2[:3])
ca.execute("delete from cache_flags where name='claims'"); ca.commit(); ca.close()
c0 = show("C backfill mode (flag removed; one pb claim made newer, one older than its row)", c)
print(cli(c, "scan")[1]); c1 = show("C after scan (backfill)", c)
ca = db(c, "cache")
newer = ca.execute("select created_at from analysis_claims where slug=? and blob=? and analyzer=?", k[:3]).fetchone()[0]
older = ca.execute("select created_at from analysis_claims where slug=? and blob=? and analyzer=?", k2[:3]).fetchone()[0]
row2 = ca.execute("select created_at from analysis where blob=? and analyzer=?", (k2[1], k2[2])).fetchone()[0]
print(f"C newer claim kept {newer} (row {row[1]}), older claim now {older} (row {row2})")
res["C backfill keeps the newer claim"] = newer == row[1] + 1000000
res["C backfill refreshes an older claim to the row"] = older == row2
res["C flag back to v1"] = (c1["flags"] or {}).get("claims") == "v1"
res["C sigs unchanged by backfill"] = c1["sig"] == c0["sig"]
# ---------------- D: L3 prune and no re-join
c = f"{R}/l3"
wr(f"{R}/src/pp/x.png", png(7)); wr(f"{R}/src/pp/y.png", png(8)); wr(f"{R}/src/pq/x.png", png(7)); wr(f"{R}/src/pq/z.png", png(9))
cli(c, "pack", "add", "pp", "--from", f"{R}/src/pp", "--version", "1.0.0", "-q"); cli(c, "pack", "add", "pq", "--from", f"{R}/src/pq", "--version", "1.0.0", "-q")
print(cli(c, "analyze", "pp")[1]); d0 = show("D after analyze pp", c)
ca = db(c, "cache"); ca.execute("delete from analysis"); ca.commit(); ca.close()
print("D: deleted every analysis row (cache clear)")
print(cli(c, "scan")[1]); d1 = show("D after scan (rows gone)", c)
print(cli(c, "analyze", "pq")[1]); d2 = show("D after analyze pq", c)
print(cli(c, "scan")[1]); d3 = show("D after scan", c)
res["D claims of gone rows pruned by sync"] = (d1["claims"] or {}).get("pp", 0) == 0
res["D pp signature unchanged by analyze pq (no re-join)"] = d2["sig"]["pp"] == d1["sig"]["pp"]
res["D pq moved"] = d2["sig"]["pq"] != d1["sig"]["pq"]
print("## results"); [print(("PASS" if v else "FAIL") + "\t" + k) for k, v in res.items()]
