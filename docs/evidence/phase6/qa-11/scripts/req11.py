#!/usr/bin/env python3
"""QA-11 check 2 (bridge side): for each pack dir under HPACKS, a fresh catalog (pack add + analyze, CLI),
then per request a fresh release bridge and one cold GET; wall time, bridge CPU (utime+stime, all
threads) and the bridge's VmHWM. Requests: /thumb/<id>/{256,1024,2048}; for SWF with N >= 2 also
?f= first, middle and last sample at 512 and 1024. The asset is the one of the pack's largest
non-PNG file (PNG if there is none). usage: req11.py PORT HPACKS pack ...  (TSV on stdout)"""
import sys, os, time, json, sqlite3, subprocess, urllib.request, urllib.error, shutil
port = int(sys.argv[1]); H = sys.argv[2]; packs = sys.argv[3:]
B = f"http://127.0.0.1:{port}"; CLI = os.environ.get("CLI", "/work/assetarium/target/release/assetarium-cli")
BRIDGE = os.environ.get("BRIDGE", "/work/assetarium/target/release/assetarium-bridge")
tck = os.sysconf("SC_CLK_TCK")
def cpu(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / tck
def samples(n):
    return list(range(1, n + 1)) if n <= 120 else [1 + (i * (n - 1)) // 119 for i in range(120)]
for pack in packs:
    cat = f"/tmp/qa11/cats/r-{pack}"; shutil.rmtree(cat, ignore_errors=True)
    env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
    subprocess.run([CLI, "pack", "add", "hp", "--from", f"{H}/{pack}", "--version", "1.0.0", "-q"], env=env, check=True, capture_output=True)
    subprocess.run([CLI, "analyze", "hp", "-q"], env=env, capture_output=True)
    ix = sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro", uri=True)
    aid, ext, hsh = ix.execute("select asset_id, ext, hash from files where asset_id is not null order by (ext='png'), size desc limit 1").fetchone()
    ca = sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/cache.sqlite3?mode=ro", uri=True)
    reqs = [(s, None) for s in (256, 1024, 2048)]
    if ext == "swf":
        r = ca.execute("select json from analysis where blob=? and analyzer='swf'", (hsh,)).fetchone()
        n = (json.loads(r[0]).get("facts") or {}).get("shownFrames") if r else None
        if n and n >= 2:
            s = samples(n); fr = sorted({s[0], s[len(s) // 2], s[-1]})
            reqs += [(sz, f) for sz in (512, 1024) for f in fr]
        print(f"# {pack} swf shownFrames={n} status={r and json.loads(r[0]).get('status')}", flush=True)
    for size, fr in reqs:
        p = subprocess.Popen([BRIDGE, "--addr", f"127.0.0.1:{port}"], env=env, stdout=open(f"/tmp/qa11/rb.log", "w"), stderr=subprocess.STDOUT)
        for _ in range(600):
            try: urllib.request.urlopen(B + "/", timeout=1).read(); break
            except urllib.error.HTTPError: break
            except Exception: time.sleep(0.05)
        time.sleep(0.3)
        c0 = cpu(p.pid); t = time.perf_counter()
        try:
            with urllib.request.urlopen(f"{B}/thumb/{aid}/{size}" + (f"?f={fr}" if fr else ""), timeout=600) as r: st, body = r.status, r.read()
        except urllib.error.HTTPError as e: st, body = e.code, e.read()
        wall = time.perf_counter() - t; c1 = cpu(p.pid)
        hwm = int([l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0].split()[1])
        p.terminate(); p.wait()
        log = open("/tmp/qa11/rb.log").read(); pan = log.lower().count("panick")
        kind = "png" if body[:4] == b"\x89PNG" else "webp" if body[8:12] == b"WEBP" else body[:70].decode("utf-8", "replace").replace("\n", " ")
        print(f"{pack}\t{ext}\t{size}\t{fr or ''}\t{st}\t{wall:.2f}\t{c1 - c0:.2f}\t{hwm // 1024}\tpanic={pan}\t{len(body)}\t{kind}", flush=True)
