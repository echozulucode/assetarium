#!/usr/bin/env python3
"""QA-11 check 3 (FE-8 M1/M2). One catalog: packs grid (60 x 1024^2 PNG), zh (q-zws-heavy-120), sh
(q-swf-heavy-120), zl (q-zws-literal-at-cap). Release bridge, fresh per scenario. usage: m12.py PORT MODE
MODE m1:  unanalysed zh: get_asset_view and frame f=1@512 fired together (both need the decode), then
          frames 2, 60, 120 @512 and 1024, thumbnail 256, view 1024 one after another; then analysed
          (fresh bridge) the same. Bridge CPU per step.
MODE m2:  drag: set_viewport(visible = 30 grid ids + the SWF), 100 frame requests 10 ms apart (sample
          order, 1024 px) in threads, 30 grid thumbnails (256) fired 0.2 s in; then the same 30 more
          grid ids without a drag as a baseline. Statuses, bodies, latencies.
MODE bad: f=0001, f=01, f=0, f=1@256, f=121, f=abc on sh."""
import sys, os, time, json, sqlite3, subprocess, urllib.request, urllib.error, threading, shutil, statistics
port = int(sys.argv[1]); mode = sys.argv[2]; pk = sys.argv[3] if len(sys.argv) > 3 else "sh"
B = f"http://127.0.0.1:{port}"; CLI = "/work/assetarium/target/release/assetarium-cli"; BRIDGE = os.environ.get("BRIDGE", "/work/assetarium/target/release/assetarium-bridge")
cat = f"/tmp/qa11/cats/m12-{mode}-{pk}"; tck = os.sysconf("SC_CLK_TCK")
env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
def cpu(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / tck
def cli(*a): return subprocess.run([CLI, *a], env=env, capture_output=True, text=True)
def setup(packs, analyze):
    shutil.rmtree(cat, ignore_errors=True)
    for name, src in packs: cli("pack", "add", name, "--from", src, "--version", "1.0.0", "-q")
    if analyze:
        for name, _ in packs: cli("analyze", name, "-q")
def ix(): return sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro", uri=True)
def ids(pack, ext): return [r[0] for r in ix().execute("select f.asset_id from files f join packs p on p.id=f.pack_id where p.slug=? and f.ext=? and f.asset_id is not null order by f.rel_path", (pack, ext))]
class Bridge:
    def __enter__(s):
        s.p = subprocess.Popen([BRIDGE, "--addr", f"127.0.0.1:{port}"], env=env, stdout=open(f"/tmp/qa11/m12-bridge.log", "w"), stderr=subprocess.STDOUT)
        for _ in range(600):
            try: urllib.request.urlopen(B + "/", timeout=1).read(); break
            except urllib.error.HTTPError: break
            except Exception: time.sleep(0.05)
        time.sleep(0.5); return s
    def cpu(s): return cpu(s.p.pid)
    def hwm(s): return int([l for l in open(f"/proc/{s.p.pid}/status") if l.startswith("VmHWM")][0].split()[1]) // 1024
    def __exit__(s, *a): s.p.terminate(); s.p.wait()
def get(path):
    t = time.perf_counter()
    try:
        with urllib.request.urlopen(B + path, timeout=600) as r: st, b = r.status, r.read()
    except urllib.error.HTTPError as e: st, b = e.code, e.read()
    return st, time.perf_counter() - t, b
def post(name, body):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST", headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    t = time.perf_counter()
    try:
        with urllib.request.urlopen(rq, timeout=600) as r: return r.status, time.perf_counter() - t, r.read()
    except urllib.error.HTTPError as e: return e.code, time.perf_counter() - t, e.read()
def desc(b): return "png" if b[:4] == b"\x89PNG" else "webp" if b[8:12] == b"WEBP" else b[:90].decode("utf-8", "replace")
def samples(n): return list(range(1, n + 1)) if n <= 120 else [1 + (i * (n - 1)) // 119 for i in range(120)]
H = "/tmp/qa11/hpacks"
if mode == "m1":
    src = {"zh": f"{H}/q-zws-heavy-120", "zl": f"{H}/q-zws-literal-at-cap", "zp": f"{H}/q-zws-py4bit-at-cap"}[pk]
    for analyzed in (False, True):
        setup([(pk, src)], analyzed)
        a = ids(pk, "swf")[0]
        with Bridge() as br:
            print(f"## {pk} analyzed={analyzed} asset={a} bridge_up_hwm={br.hwm()}MB", flush=True)
            res = {}
            def view(): res["view"] = post("get_asset_view", {"id": a})
            def fr1(): res["f1@512"] = get(f"/thumb/{a}/512?f=1")
            c0 = br.cpu(); t0 = time.perf_counter()
            th = [threading.Thread(target=view), threading.Thread(target=fr1)]; [t.start() for t in th]; [t.join() for t in th]
            print(f"concurrent view+f1: wall {time.perf_counter() - t0:.2f}s bridge_cpu {br.cpu() - c0:.2f}s", flush=True)
            for k, (st, dt, b) in res.items():
                extra = ""
                if k == "view":
                    try:
                        v = json.loads(b); extra = json.dumps(v.get("view", v))[:300]
                    except Exception: extra = desc(b)
                print(f"  {k}: {st} {dt:.2f}s {desc(b) if k != 'view' else extra}", flush=True)
            n = 120 if pk == "zh" else 2
            later = [f"/thumb/{a}/512?f=2", f"/thumb/{a}/1024?f=2", f"/thumb/{a}/256", f"/thumb/{a}/1024", f"/thumb/{a}/2048"]
            if n == 120: later += [f"/thumb/{a}/512?f=60", f"/thumb/{a}/1024?f=120", f"/thumb/{a}/512?f=119"]
            for u in later:
                c0 = br.cpu(); st, dt, b = get(u)
                print(f"  {u.split('/', 3)[3]}: {st} {dt:.2f}s cpu {br.cpu() - c0:.2f}s {desc(b)}", flush=True)
            # concurrent distinct frames (pool: 1 worker on 2 cores; one runs, one waits per asset)
            c0 = br.cpu(); t0 = time.perf_counter(); r2 = {}
            fs = [3, 4, 5, 6] if n == 120 else []
            def one(f): r2[f] = get(f"/thumb/{a}/512?f={f}")
            th = [threading.Thread(target=one, args=(f,)) for f in fs]; [t.start() for t in th]; [t.join() for t in th]
            if fs: print(f"  4 concurrent frames 3-6@512: wall {time.perf_counter() - t0:.2f}s cpu {br.cpu() - c0:.2f}s " + " ".join(f"f{f}={r2[f][0]}/{r2[f][1]:.2f}s/{desc(r2[f][2])[:40]}" for f in fs), flush=True)
            print(f"  VmHWM {br.hwm()} MB", flush=True)
elif mode == "m2":
    src = {"sh": f"{H}/q-swf-heavy-120", "zh": f"{H}/q-zws-heavy-120"}[pk]
    setup([("grid", "/tmp/qa11/packs/grid"), (pk, src)], True)
    g = ids("grid", "png"); a = ids(pk, "swf")[0]; s = samples(120)
    def drag_run(label, grid_ids, drag):
        with Bridge() as br:
            post("set_viewport", {"visible": grid_ids + [a], "nearby": []})
            out = {"frames": {}, "grid": {}}
            def fr(i, f): out["frames"][i] = (f,) + get(f"/thumb/{a}/1024?f={f}")
            def gr(x): out["grid"][x] = get(f"/thumb/{x}/256")
            th = []; t0 = time.perf_counter(); c0 = br.cpu()
            if drag:
                def driver():
                    for i, f in enumerate(s[:100]):
                        t = threading.Thread(target=fr, args=(i, f)); t.start(); th.append(t); time.sleep(0.01)
                d = threading.Thread(target=driver); d.start()
                time.sleep(0.2)
            gt = [threading.Thread(target=gr, args=(x,)) for x in grid_ids]; [t.start() for t in gt]; [t.join() for t in gt]
            grid_done = time.perf_counter() - t0
            if drag: d.join(); [t.join() for t in th]
            total = time.perf_counter() - t0
            gl = sorted(v[1] for v in out["grid"].values()); gs = {}
            for v in out["grid"].values(): gs[v[0]] = gs.get(v[0], 0) + 1
            print(f"## {label}: grid {len(gl)} statuses {gs} latency p50 {statistics.median(gl):.2f}s max {gl[-1]:.2f}s, all grid done at {grid_done:.2f}s; total {total:.2f}s, bridge cpu {br.cpu() - c0:.2f}s, VmHWM {br.hwm()} MB", flush=True)
            if drag:
                fs = {}
                for i in sorted(out["frames"]):
                    f, st, dt, b = out["frames"][i]; k = (st, desc(b)[:60]); fs.setdefault(k, []).append((f, round(dt, 2)))
                for k, v in fs.items(): print(f"  frames {k}: n={len(v)} {v[:8]}{' ...' if len(v) > 8 else ''} last={v[-1]}", flush=True)
                # which frames were rendered (cache rows)
                ca = sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/cache.sqlite3?mode=ro", uri=True)
                rows = [r[0] for r in ca.execute("select key from thumbs where key like '%#f%'")] if "key" in [c[1] for c in ca.execute("pragma table_info(thumbs)")] else []
                print(f"  frame rows cached: {len(rows)}", flush=True)
            # after the drag: the newest frame and a re-request of the last one
            if drag:
                st, dt, b = get(f"/thumb/{a}/1024?f={s[99]}"); print(f"  re-request last frame {s[99]}: {st} {dt:.2f}s {desc(b)[:40]}", flush=True)
    drag_run("baseline (no drag), grid 0-29", g[:30], False)
    drag_run(f"drag {pk}, grid 30-59", g[30:60], True)
elif mode == "bad":
    setup([("sh", f"{H}/q-swf-heavy-120")], True); a = ids("sh", "swf")[0]
    with Bridge() as br:
        for q in ("512?f=1", "512?f=0001", "512?f=01", "512?f=0", "256?f=1", "2048?f=1", "512?f=121", "512?f=abc", "512?f=-1", "512?f=1&f=2", "512?f=", "1024?f=0120", "1024?f=120"):
            st, dt, b = get(f"/thumb/{a}/{q}"); print(f"{q}\t{st}\t{dt:.2f}s\t{desc(b)[:80]}", flush=True)
