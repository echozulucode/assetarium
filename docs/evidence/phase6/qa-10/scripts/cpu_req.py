#!/usr/bin/env python3
"""QA-10: wall and bridge CPU time (utime+stime from /proc, all threads) of one cold request: for each
spec a fresh catalog (pack add + analyze of /tmp/qa10/hpacks/<pack>) and a fresh bridge, then the request
for the pack's largest file's asset. usage: cpu_req.py PORT pack:size[:frame] ..."""
import sys, os, time, json, sqlite3, subprocess, urllib.request, urllib.error
port = int(sys.argv[1]); B = f"http://127.0.0.1:{port}"
tck = os.sysconf("SC_CLK_TCK")
def cpu(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split(); return (int(f[11]) + int(f[12])) / tck
import shutil
for spec in sys.argv[2:]:
    parts = spec.split(":"); pack, size = parts[0], parts[1]; fr = parts[2] if len(parts) > 2 else None
    cat = "/tmp/qa10/cats/cold"; shutil.rmtree(cat, ignore_errors=True)
    env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
    subprocess.run(["/tmp/qa10/bin/assetarium-cli", "pack", "add", "cold", "--from", f"/tmp/qa10/hpacks/{pack}", "--version", "1.0.0", "-q"], env=env, check=True, capture_output=True)
    subprocess.run(["/tmp/qa10/bin/assetarium-cli", "analyze", "cold", "-q"], env=env, capture_output=True)
    ix = sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro", uri=True)
    p = subprocess.Popen([os.environ.get("BRIDGE", "/tmp/qa10/bin/assetarium-bridge"), "--addr", f"127.0.0.1:{port}"], env=env, stdout=open("/tmp/qa10/cold-bridge.log","w"), stderr=subprocess.STDOUT)
    for _ in range(600):
        try: urllib.request.urlopen(B + "/", timeout=1).read(); break
        except urllib.error.HTTPError: break
        except Exception: time.sleep(0.05)
    time.sleep(0.5)
    aid = ix.execute("select asset_id from files where asset_id is not null order by size desc limit 1").fetchone()[0]
    c0 = cpu(p.pid); t = time.perf_counter()
    try:
        with urllib.request.urlopen(f"{B}/thumb/{aid}/{size}" + (f"?f={fr}" if fr else ""), timeout=300) as r: st, n = r.status, len(r.read())
    except urllib.error.HTTPError as e: st, n = e.code, len(e.read())
    wall = time.perf_counter() - t; c1 = cpu(p.pid)
    hwm = [l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0].split()[1]
    p.terminate(); p.wait()
    load = open("/proc/loadavg").read().split()[0]
    print(f"{spec}\t{aid}\tstatus={st}\tbytes={n}\twall={wall:.2f}s\tbridge_cpu={c1 - c0:.2f}s\tVmHWM={hwm}kB\tload1={load}", flush=True)
