import sys, os, time, sqlite3, subprocess, urllib.request, urllib.error, threading, shutil
pack=sys.argv[1]; port=int(sys.argv[2]); reqs=sys.argv[3:]
B=f"http://127.0.0.1:{port}"; cat="/tmp/qa10/cats/cold"; shutil.rmtree(cat, ignore_errors=True)
env=dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
subprocess.run(["/tmp/qa10/bin/assetarium-cli","pack","add","cold","--from",f"/tmp/qa10/hpacks/{pack}","--version","1.0.0","-q"],env=env,check=True,capture_output=True)
subprocess.run(["/tmp/qa10/bin/assetarium-cli","analyze","cold","-q"],env=env,capture_output=True)
aid=sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro",uri=True).execute("select asset_id from files where asset_id is not null order by size desc limit 1").fetchone()[0]
p=subprocess.Popen(["/tmp/qa10/bin/assetarium-bridge","--addr",f"127.0.0.1:{port}"],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
for _ in range(600):
    try: urllib.request.urlopen(B+"/",timeout=1).read(); break
    except urllib.error.HTTPError: break
    except Exception: time.sleep(0.05)
res={}
def one(r):
    t=time.perf_counter()
    try:
        with urllib.request.urlopen(f"{B}/thumb/{aid}/{r}",timeout=300) as x: st=x.status; x.read()
    except urllib.error.HTTPError as e: st=e.code
    res[r]=(st, round(time.perf_counter()-t,2))
ts=[threading.Thread(target=one,args=(r,)) for r in reqs]; t0=time.perf_counter()
[t.start() for t in ts]; [t.join() for t in ts]
hwm=[l for l in open(f"/proc/{p.pid}/status") if l.startswith("VmHWM")][0].split()[1]
p.terminate(); p.wait()
print(pack, "concurrent", res, "total", round(time.perf_counter()-t0,2), "VmHWM_kB", hwm, "load", open("/proc/loadavg").read().split()[0])
