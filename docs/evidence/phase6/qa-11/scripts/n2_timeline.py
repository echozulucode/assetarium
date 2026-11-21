#!/usr/bin/env python3
# QA-9 N2: start a release bridge on a catalog, record the lifetime of the "card-versions" thread
# (polled from /proc every 5 ms), and time 200-row get_cards calls from the first moment the bridge
# answers until 3 s after the pass ended, then 100 more warm calls. One JSON line out.
import urllib.error, sys, os, time, json, struct, subprocess, threading, statistics, urllib.request, collections
label, fmts, cat, port = sys.argv[1], [f for f in sys.argv[2].split(",") if f], sys.argv[3], int(sys.argv[4])
CAP = float(os.environ.get("CAP", "120"))
B = f"http://127.0.0.1:{port}"
env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
log = open(f"/tmp/qa11/bridge-{port}.log", "w")
t0 = time.perf_counter()
p = subprocess.Popen([os.environ.get("BRIDGE", "/tmp/qa11/bin/assetarium-bridge"), "--addr", f"127.0.0.1:{port}"], env=env, stdout=log, stderr=log)
seen = {"first": None, "last": None, "names": collections.Counter()}
stop = False
def poll():
    while not stop:
        now = time.perf_counter() - t0; hit = False
        try:
            for tid in os.listdir(f"/proc/{p.pid}/task"):
                try: n = open(f"/proc/{p.pid}/task/{tid}/comm").read().strip()
                except OSError: continue
                if n == "card-versions":
                    hit = True
        except OSError: pass
        if hit:
            if seen["first"] is None: seen["first"] = now
            seen["last"] = now
        time.sleep(0.005)
th = threading.Thread(target=poll, daemon=True); th.start()
def post(name, body, raw=False):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST",
        headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq) as r: b = r.read()
    return b if raw else json.loads(b)
while True:
    try: urllib.request.urlopen(B + "/", timeout=1).read(); break
    except urllib.error.HTTPError: break
    except Exception:
        if p.poll() is not None: sys.exit("bridge died")
        time.sleep(0.01)
t_up = time.perf_counter() - t0
print("up", t_up, file=sys.stderr, flush=True)
b = post("search", {"q": {"query": "", "filters": {"packs": [os.environ.get("PACK", "deps")], "formats": fmts}}}, raw=True)
c, g = struct.unpack("<Iq", b[4:16]); rows = list(struct.unpack(f"<{(len(b)-16)//4}I", b[16:]))
t_search = time.perf_counter() - t0
print("searched", c, t_search, file=sys.stderr, flush=True)
calls = []; i = 0; empty_ver = 0; total = 0
def one(i):
    global empty_ver, total
    off = (i * 7919 * 200 + 333) % (len(rows) - 200); win = rows[off:off + 200]
    ts = time.perf_counter() - t0
    t = time.perf_counter(); r = post("get_cards", {"generation": g, "rows": win}); d = (time.perf_counter() - t) * 1000
    total += len(r["cards"]); empty_ver += sum(1 for x in r["cards"] if not x.get("thumbVersion"))
    return ts, d
deadline = None
while True:
    ts, d = one(i); i += 1; calls.append((round(ts, 3), round(d, 2)))
    done = seen["first"] is not None and (time.perf_counter() - t0) - seen["last"] > 0.05
    if done and deadline is None: deadline = time.perf_counter() - t0 + 3.0
    if deadline is not None and time.perf_counter() - t0 > deadline: break
    if time.perf_counter() - t0 > CAP: break
WARM_N = int(os.environ.get("WARM_N", "100"))
warm = [one(i + k)[1] for k in range(WARM_N)]
warm2000 = []
for k in range(23):
    off = (k * 9973 * 2000 + 17) % max(1, len(rows) - 2000); win = rows[off:off + 2000]
    t = time.perf_counter(); post("get_cards", {"generation": g, "rows": win}); warm2000.append((time.perf_counter() - t) * 1000)
stop = True; th.join()
hwm = [l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0].split()[1]
p.terminate(); p.wait()
def pct(ts):
    ts = sorted(ts); return {"n": len(ts), "p50": round(statistics.median(ts), 2), "p95": round(ts[max(0, int(len(ts) * 0.95) - 1)], 2), "max": round(ts[-1], 2)} if ts else None
pass_end = seen["last"]
def win(a, b2): return [d for ts, d in calls if a <= ts < b2]
out = {"label": label, "formats": fmts, "rows": c, "t_bridge_up_s": round(t_up, 3), "t_search_s": round(t_search, 3),
       "pass_first_seen_s": seen["first"] and round(seen["first"], 3), "pass_last_seen_s": pass_end and round(pass_end, 3),
       "pass_duration_s": seen["first"] is not None and round(pass_end - seen["first"], 3),
       "cold_first10_ms": [d for _, d in calls[:10]],
       "during_pass": pct(win(0, pass_end or 0)), "first_1p5s_after_up": pct(win(0, t_up + 1.5)),
       "after_1p5s_before_pass_end": pct(win(t_up + 1.5, pass_end or 0)),
       "after_pass_3s": pct(win((pass_end or 0) + 0.05, 1e9)), "warm_200_xN": pct(warm), "warm_2000": pct(warm2000[3:]),
       "cards_empty_version_frac": round(empty_ver / max(1, total), 3), "VmHWM_kB": int(hwm), "timeline": calls}
print(json.dumps(out))
