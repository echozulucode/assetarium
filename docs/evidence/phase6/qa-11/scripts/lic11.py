#!/usr/bin/env python3
"""QA-11 check 4: licence probes. Generates QA-10's gen_lic10.py set (QA-8/9/10 positives and negatives)
plus FE-8 M3 (4 EULA texts), L8 (2 texts), M4 (261 KB hostile file and variants) and QA-11 boundary
probes; runs preflight_pack on each folder through a release bridge (one catalog), prints verdicts
and the call time. usage: lic11.py PORT OUT_DIR"""
import sys, os, json, time, subprocess, urllib.request, urllib.error, shutil, zlib, struct
port = int(sys.argv[1]); out = sys.argv[2]; B = f"http://127.0.0.1:{port}"
shutil.rmtree(out, ignore_errors=True); os.makedirs(out)
subprocess.run([sys.executable, "-I", "/tmp/qa11/scripts/gen_lic10.py", out], check=True)
exp = json.load(open(f"{out}/expect.json"))
def png():
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(bytes([0, 1, 2, 3, 4]))) + ch(b"IEND", b"")
E = "END USER LICENSE AGREEMENT\n"
X = {
 # FE-8 M3 (must not suggest)
 "m3-1-unlike": ("License.txt", E + "Unlike our free CC0 packs, this pack is sold under a commercial licence. All rights reserved. Redistribution is prohibited.\n", None),
 "m3-2-other-packs": ("License.txt", E + "Our other packs are CC0. This pack is licensed for use in a single game only. All rights reserved.\n", None),
 "m3-3-looking": ("License.txt", E + "Looking for CC0 assets? Visit our website. This licence is non-transferable and redistribution is prohibited. All rights reserved.\n", None),
 "m3-4-without": ("License.txt", E + "These assets are provided without a CC0 dedication; all rights reserved.\n", None),
 # M3 variants without the EULA heading (QA-11)
 "m3-1-noheading": ("License.txt", "Unlike our free CC0 packs, this pack is sold under a commercial licence. All rights reserved.\n", None),
 "m3-2-noheading": ("License.txt", "Our other packs are CC0. This pack is licensed for use in a single game only. Redistribution is prohibited.\n", "obs"),
 "m3-proprietary": ("License.txt", "Proprietary licence. CC0 does not apply.\n", None),
 "m3-commercial-licence-lower": ("License.txt", "This is a commercial license. Our CC0 packs are elsewhere.\n", None),
 "m3-eula-word": ("EULA.txt", "End-user licence: you may use these in one game. Our CC0 packs are free.\n", "obs"),
 "m3-except": ("License.txt", "Everything is CC0 except the music, which is all rights reserved.\n", None),
 "m3-3-no-arr": ("License.txt", E + "Looking for CC0 assets? Visit our website. This licence is non-transferable and redistribution is prohibited.\n", "obs"),
 "m3-paid": ("License.txt", "Unlike our free CC0 packs, this is a paid pack. You may use it in one game. Redistribution is prohibited.\n", "obs"),
 "m3-store-eula": ("License.txt", "The Standard Asset Store EULA applies to this package. Our free packs on our website are CC0.\n", "obs"),
 "m3-nor": ("License.txt", "Neither the fonts nor the CC0 sound pack are included.\n", "obs"),
 # deed URL / legal code exempt from the commercial guard (must suggest)
 "m3-deed-with-arr": ("License.txt", "All rights reserved for the logo. The art is CC0: https://creativecommons.org/publicdomain/zero/1.0/\n", "CC0-1.0"),
 # L8 (should suggest after WP-77C)
 "l8-attrib-not-required": ("License.txt", "Attribution not required (CC0).\n", "CC0-1.0"),
 "l8-no-rights-reserved": ("License.txt", "No rights reserved: CC0 1.0 Universal public domain dedication\n", "CC0-1.0"),
 # M4 hostile scans (must answer fast; must not suggest)
 "m4-aio": ("License.txt", "a.io/cc0 " * 29000, None),
 "m4-www": ("License.txt", "www.a.io/cc0 " * 20000, None),
 "m4-not": ("License.txt", "not cc0 " * 32000, None),
 "m4-cc0-words-no-end": ("License.txt", "x " * 60000 + "cc0 " * 30000, "any"),
 "m4-url-scheme": ("License.txt", "http://a.io/cc0 " * 16000, None),
}
for name, (fn, text, e) in X.items():
    d = f"{out}/{name}"; os.makedirs(d, exist_ok=True); open(f"{d}/{fn}", "w").write(text); open(f"{d}/a.png", "wb").write(png()); exp[name] = e
cat = "/tmp/qa11/cats/lic"; shutil.rmtree(cat, ignore_errors=True)
env = dict(os.environ, XDG_DATA_HOME=f"{cat}/xdg", ASSETARIUM_CATALOG=f"{cat}/catalog", ASSETARIUM_ROOTS=f"{cat}/roots.toml")
os.makedirs(f"{cat}/seed"); open(f"{cat}/seed/a.png", "wb").write(png())
subprocess.run(["/work/assetarium/target/release/assetarium-cli", "pack", "add", "seed", "--from", f"{cat}/seed", "--version", "1.0.0", "-q"], env=env, check=True, capture_output=True)
p = subprocess.Popen([os.environ.get("BRIDGE", "/work/assetarium/target/release/assetarium-bridge"), "--addr", f"127.0.0.1:{port}", "--allow-writes"], env=env, stdout=open("/tmp/qa11/lic-bridge.log", "w"), stderr=subprocess.STDOUT)
for _ in range(600):
    try: urllib.request.urlopen(B + "/", timeout=1).read(); break
    except urllib.error.HTTPError: break
    except Exception: time.sleep(0.05)
def post(name, body):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST", headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq, timeout=600) as r: return json.loads(r.read())
first = True; fails = 0
for name in sorted(exp):
    d = f"{out}/{name}"
    if not os.path.isdir(d): continue
    t = time.perf_counter(); r = post("preflight_pack", {"dir": d}); dt = (time.perf_counter() - t) * 1000
    lic = r.get("license") or {}
    if first: print("# preflight_pack license keys:", sorted(lic.keys()), file=sys.stderr); first = False
    sug = lic.get("suggested"); amb = lic.get("ambiguous")
    cands = [(c.get("file") or c.get("path"), c.get("suggested")) for c in lic.get("candidates", [])]
    e = exp[name]
    verdict = "OBS" if e in ("obs", "any") else ("PASS" if sug == e else "FAIL")
    fails += verdict == "FAIL"
    print(f"{verdict}\t{name}\texpect={e}\tsuggested={sug}\tambiguous={amb}\t{dt:.1f} ms\t{cands}", flush=True)
p.terminate(); p.wait()
print(f"# FAIL count {fails}")
