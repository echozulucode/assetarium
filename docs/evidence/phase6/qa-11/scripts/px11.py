#!/usr/bin/env python3
"""QA-11 check 7: pixel regression HEAD vs an older build on identical catalog copies. usage:
px11.py setup CATBASE                  -> builds CATBASE-new (HEAD CLI: add packs, analyze) and copies it to CATBASE-old
px11.py fetch CATDIR BRIDGE PORT OUT   -> every asset: /thumb/<id>/{128,256,1024,2048}, SWF frames (first, mid, last @512)
px11.py cmp OUT_A OUT_B                -> status and decoded RGBA per request"""
import sys, os, json, shutil, sqlite3, subprocess, time, urllib.request, urllib.error, io, hashlib
CLI = "/work/assetarium/target/release/assetarium-cli"
def env(c): return dict(os.environ, XDG_DATA_HOME=f"{c}/xdg", ASSETARIUM_CATALOG=f"{c}/catalog", ASSETARIUM_ROOTS=f"{c}/roots.toml")
PACKS = [("syn", "/tmp/qa11/synpack"), ("syn8", "/tmp/qa11/synpack8"), ("kk", "/tmp/qa11/kaykit"), ("dep", "/tmp/qa11/regdeps"), ("wp13", "/tmp/qa11/regwp13")]
mode = sys.argv[1]
if mode == "setup":
    base = sys.argv[2]; c = base + "-new"; shutil.rmtree(c, ignore_errors=True); shutil.rmtree(base + "-old", ignore_errors=True)
    for n, s in PACKS:
        r = subprocess.run([CLI, "pack", "add", n, "--from", s, "--version", "1.0.0", "-q"], env=env(c), capture_output=True, text=True); print(n, r.returncode, r.stderr.strip()[:200])
    r = subprocess.run([CLI, "analyze"], env=env(c), capture_output=True, text=True); print(r.stdout[-600:], r.stderr[-300:])
    shutil.copytree(c, base + "-old", symlinks=True)
elif mode == "fetch":
    c, bridge, port, out = sys.argv[2], sys.argv[3], int(sys.argv[4]), sys.argv[5]; B = f"http://127.0.0.1:{port}"
    ix = sqlite3.connect(f"file:{c}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro", uri=True)
    ca = sqlite3.connect(f"file:{c}/xdg/com.echozed.assetarium/cache.sqlite3?mode=ro", uri=True)
    assets = list(ix.execute("select a.id, p.slug, (select f.rel_path from files f where f.asset_id=a.id order by f.size desc limit 1), (select f.ext from files f where f.asset_id=a.id order by f.size desc limit 1), (select f.hash from files f where f.asset_id=a.id order by f.size desc limit 1) from assets a join packs p on p.id=a.pack_id order by p.slug, 3"))
    p = subprocess.Popen([bridge, "--addr", f"127.0.0.1:{port}"], env=env(c), stdout=open(out + ".log", "w"), stderr=subprocess.STDOUT)
    for _ in range(600):
        try: urllib.request.urlopen(B + "/", timeout=1).read(); break
        except urllib.error.HTTPError: break
        except Exception: time.sleep(0.05)
    res = {}
    def get(u):
        for attempt in range(40):
            try:
                with urllib.request.urlopen(B + u, timeout=120) as r: return r.status, r.read()
            except urllib.error.HTTPError as e:
                b = e.read()
                if e.code == 503 and attempt < 39: time.sleep(0.25); continue
                return e.code, b
    for aid, slug, rel, ext, h in assets:
        urls = [f"/thumb/{aid}/{s}" for s in (128, 256, 1024, 2048)]
        if ext == "swf":
            row = ca.execute("select json from analysis where blob=? and analyzer='swf'", (h,)).fetchone()
            n = json.loads(row[0]).get("facts", {}).get("shownFrames", 0) if row else 0
            if n >= 2:
                smp = list(range(1, n + 1)) if n <= 120 else [1 + (i * (n - 1)) // 119 for i in range(120)]
                urls += [f"/thumb/{aid}/512?f={f}" for f in sorted({smp[0], smp[len(smp) // 2], smp[-1]})]
        for u in urls:
            st, b = get(u); res[f"{slug}/{rel} {u.split('/', 3)[3]}"] = (st, b)
    p.terminate(); p.wait()
    os.makedirs(out, exist_ok=True)
    idx = {}
    for k, (st, b) in res.items():
        hsh = hashlib.sha256(b).hexdigest()[:16]; open(f"{out}/{hsh}", "wb").write(b); idx[k] = [st, hsh, len(b)]
    json.dump(idx, open(f"{out}/index.json", "w"), indent=0); print(len(idx), "requests")
elif mode == "cmp":
    from PIL import Image
    a, b = sys.argv[2], sys.argv[3]; A = json.load(open(f"{a}/index.json")); Bi = json.load(open(f"{b}/index.json"))
    def px(d, h):
        try:
            im = Image.open(io.BytesIO(open(f"{d}/{h}", "rb").read())); return im.size, im.convert("RGBA").tobytes()
        except Exception: return None, open(f"{d}/{h}", "rb").read()[:200]
    same = diff = 0; stat = {}
    for k in sorted(set(A) | set(Bi)):
        x, y = A.get(k), Bi.get(k)
        if not x or not y: print("MISSING", k, x, y); diff += 1; continue
        sx, sy = x[0], y[0]
        if sx != sy: print("STATUS", k, x, y); diff += 1; continue
        if sx != 200:
            if open(f"{a}/{x[1]}", "rb").read() != open(f"{b}/{y[1]}", "rb").read(): print(f"BODY{sx}", k, open(f"{a}/{x[1]}", "rb").read()[:80], open(f"{b}/{y[1]}", "rb").read()[:80])
            stat[sx] = stat.get(sx, 0) + 1; same += 1; continue
        (za, pa), (zb, pb) = px(a, x[1]), px(b, y[1])
        if za == zb and pa == pb: same += 1; stat[200] = stat.get(200, 0) + 1
        else:
            nd = sum(1 for i in range(0, min(len(pa), len(pb)), 4) if pa[i:i + 4] != pb[i:i + 4]) if za == zb else -1
            print("PIXELS", k, za, zb, "differing px", nd); diff += 1
    print(f"identical {same}, different {diff}, statuses {stat}")
