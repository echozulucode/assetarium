#!/usr/bin/env python3
"""QA-10 check 3 (bridge part): for each hostile pack, a fresh release bridge; for every asset: the
viewer source, the 2048 and 1024 views, the 256 thumbnail, and for a SWF timeline the first, middle and
last sampled frames at 1024 and 512. One TSV line per request; bridge VmHWM per pack.
usage: hostile_views10.py CATDIR PORT pack..."""
import sys, os, json, time, sqlite3, subprocess, urllib.request, urllib.error
cat, port, packs = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
B = f"http://127.0.0.1:{port}"
env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
ix = sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro", uri=True)
def post(name, body):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST",
        headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq, timeout=300) as r: return json.loads(r.read())
def get(path):
    t = time.perf_counter()
    try:
        with urllib.request.urlopen(B + path, timeout=300) as r: st, b, h = r.status, r.read(), dict(r.headers)
    except urllib.error.HTTPError as e: st, b, h = e.code, e.read(), dict(e.headers)
    except Exception as e: st, b, h = "EXC", str(e).encode(), {}
    return st, b, h, (time.perf_counter() - t) * 1000
for pack in packs:
    log = open(f"/tmp/qa10/hb-{port}.log", "w")
    p = subprocess.Popen(["/tmp/qa10/bin/assetarium-bridge", "--addr", f"127.0.0.1:{port}"], env=env, stdout=log, stderr=log)
    for _ in range(600):
        try: urllib.request.urlopen(B + "/", timeout=1).read(); break
        except urllib.error.HTTPError: break
        except Exception: time.sleep(0.05)
    ids = [r[0] for r in ix.execute("select a.id from assets a join packs p on p.id=a.pack_id where p.slug=?", (pack,))]
    for aid in ids:
        t = time.perf_counter()
        try: v = post("get_asset_view", {"id": aid}).get("viewer") or {}
        except Exception as e: v = {"kind": f"EXC {e}"}
        tv = (time.perf_counter() - t) * 1000
        rv = v.get("view") or {}; tl = rv.get("timeline")
        print(f"{pack}\t{aid}\tview\t{v.get('kind')}\t{tv:.0f}ms\t{(v.get('problem') or '')[:60]}\tsizes={rv.get('sizes')} tl={'%d/%d' % (tl['frames'], len(tl['sample'])) if tl else None}", flush=True)
        reqs = [f"/thumb/{aid}/2048", f"/thumb/{aid}/1024", f"/thumb/{aid}/256"]
        if tl:
            s = tl["sample"]
            for f in (s[0], s[len(s) // 2], s[-1]):
                reqs += [f"/thumb/{aid}/1024?f={f}", f"/thumb/{aid}/512?f={f}"]
        for r in reqs:
            st, b, h, ms = get(r)
            ct = h.get("Content-Type") or h.get("content-type") or ""
            print(f"{pack}\t{aid}\t{r.split(aid)[1]}\t{st}\t{ms:.0f}ms\t{len(b)}\t{ct}\t{(h.get('Cache-Control') or h.get('cache-control') or '')[:10]}\t{b[:50] if not ct.startswith('image') else ''}", flush=True)
    alive = p.poll() is None
    hwm = [l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0].split()[1] if alive else "DEAD"
    p.terminate(); p.wait(); log.close()
    pan = open(f"/tmp/qa10/hb-{port}.log").read().lower().count("panick")
    print(f"{pack}\tBRIDGE\tVmHWM_kB={hwm}\talive={alive}\tpanics_in_log={pan}", flush=True)
