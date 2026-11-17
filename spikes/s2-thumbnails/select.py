#!/usr/bin/env python3
"""WP-S2 deterministic sample selector.  Usage: select.py <game-assets-root> <outdir>
Reads only the JSON header of each chosen file. KayKit inventory comes from the S1 manifest
(no tree walk); Kenney tree is listed with os.walk (3D assets only)."""
import sys, os, json, struct, hashlib, unicodedata, collections, posixpath, urllib.parse

ROOT = sys.argv[1]; OUT = sys.argv[2]
KAY_ROOT = "The Complete KayKit Collection v6.1"
KEN_ROOT = "Kenney Game Assets All-in-1 3.5.0/3D assets"
MANIFEST = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "s1-identity", "out", "v61.manifest.ndjson")
WIN_ROOT = "C:\\resources\\game-assets\\"

def hkey(rel):
    return hashlib.sha256(unicodedata.normalize("NFC", rel).lower().encode()).hexdigest()

def header(rel):
    p = os.path.join(ROOT, rel)
    with open(p, "rb") as f:
        if rel.endswith(".glb"):
            h = f.read(20)
            ln, ty = struct.unpack("<II", h[12:20])
            assert ty == 0x4E4F534A, "first chunk not JSON"
            return json.loads(f.read(ln))
        return json.load(f)

def describe(rel):
    j = header(rel)
    base = posixpath.dirname(rel)
    uris, bad = [], []
    for kind in ("buffers", "images"):
        for o in j.get(kind, []):
            u = o.get("uri")
            if u is None: continue
            if u.startswith("data:"): continue
            d = urllib.parse.unquote(u)
            if d.startswith("/") or "\\" in d or (len(d) > 1 and d[1] == ":") or ".." in d.split("/"):
                bad.append((u, "rejected")); continue
            r = posixpath.normpath(posixpath.join(base, d))
            if not os.path.isfile(os.path.join(ROOT, r)): bad.append((u, "missing"))
            else: uris.append(r)
    textured = any("baseColorTexture" in m.get("pbrMetallicRoughness", {}) for m in j.get("materials", []))
    return dict(path=rel, skins=len(j.get("skins", [])), animations=len(j.get("animations", [])),
                meshes=len(j.get("meshes", [])), images=len(j.get("images", [])),
                extensionsUsed=j.get("extensionsUsed", []), textured=textured,
                uris=uris, bad_uris=bad)

def round_robin(groups, n, accept):
    """groups: dict name -> list of candidate paths in hash order. Returns chosen list of descriptors."""
    names = sorted(groups); idx = {g: 0 for g in names}; out = []; rows = {}
    while len(out) < n:
        progressed = False
        for g in names:
            while idx[g] < len(groups[g]):
                rel = groups[g][idx[g]]; idx[g] += 1
                d = describe(rel)
                if accept(d):
                    d["group"] = g; out.append(d); progressed = True; break
            if len(out) >= n: break
        if not progressed: break
    return out

def hsorted(l): return sorted(l, key=hkey)

# ---------- KayKit
kay = []
for line in open(MANIFEST):
    p = json.loads(line)["path"]
    if p.endswith((".gltf", ".glb")): kay.append(KAY_ROOT + "/" + p)
CHARDIRS = {"characters", "character", "mannequin character"}
EXCL = {"animations", "samples", "source", "color2", "color3", "color4", "color5", "color6", "color7", "color8", "green", "red", "yellow"}
def kgroup(rel):
    top = rel.split("/")[1]
    for k, v in (("Adventurers", "adv"), ("Skeletons", "skel"), ("Mystery Monthly Series 4", "mm4"),
                 ("Mystery Monthly Series 5", "mm5"), ("Mystery Monthly Series 6", "mm6"),
                 ("Prototype Bits", "proto"), ("Character Animations", "anim")):
        if k in top: return v
    return None
rig = collections.defaultdict(list); stat = collections.defaultdict(list)
for rel in kay:
    parts = [x.lower() for x in rel.split("/")[1:-1]]
    if "animations" in parts: continue
    if rel.endswith(".glb") and any(x in CHARDIRS for x in parts):
        g = kgroup(rel)
        if g: rig[g].append(rel)
    elif rel.endswith(".gltf") and not any(x in EXCL for x in parts) and "source" not in rel.lower():
        stat[rel.split("/")[1]].append(rel)
for d in (rig, stat):
    for k in d: d[k] = hsorted(d[k])
kay_rig = round_robin(rig, 20, lambda d: d["skins"] > 0)
for d in kay_rig: d["stratum"] = "kaykit-rigged"
kay_stat = round_robin(stat, 80, lambda d: d["skins"] == 0)
for d in kay_stat: d["stratum"] = "kaykit-static"

# ---------- Kenney
base = os.path.join(ROOT, KEN_ROOT)
CHAR_KITS = ["Blocky Characters", "Cube Pets", "Mini Arena", "Mini Characters", "Mini Dungeon"]
kits = collections.defaultdict(lambda: collections.defaultdict(list))
for kit in sorted(os.listdir(base)):
    if kit.startswith("Animated Characters"): continue
    for dp, dn, fn in os.walk(os.path.join(base, kit)):
        for f in fn:
            if f.endswith((".glb", ".gltf")):
                rel = os.path.relpath(os.path.join(dp, f), ROOT).replace(os.sep, "/")
                fmt = dp.replace(os.sep, "/").rsplit("/", 1)[1].lower()
                kits[kit][fmt].append(rel)
anim = {}; nat = {}; ken_static = {}
for kit, fm in kits.items():
    if kit in CHAR_KITS:
        anim[kit] = hsorted(fm.get("glb format", []) or sum(fm.values(), []))
    elif kit == "Nature Kit (Classic)":
        nat[kit] = hsorted(fm["gltf format"])
    else:
        ken_static[kit] = hsorted(fm["glb format"] if "glb format" in fm else fm["gltf format"])
ken_anim = round_robin(anim, 15, lambda d: d["skins"] > 0 or d["animations"] > 0)
for d in ken_anim: d["stratum"] = "kenney-animated"
ken_nat = round_robin(nat, 5, lambda d: True)
for d in ken_nat: d["stratum"] = "kenney-nature-classic"
ken_stat = round_robin(ken_static, 80, lambda d: d["skins"] == 0 and d["animations"] == 0)
for d in ken_stat: d["stratum"] = "kenney-static"

sample = kay_rig + kay_stat + ken_anim + ken_nat + ken_stat
for i, d in enumerate(sample):
    d["id"] = i; d["pack"] = "kaykit" if d["stratum"].startswith("kaykit") else "kenney"
    d["files"] = [d["path"]] + d["uris"]
strata = collections.Counter(d["stratum"] for d in sample)
files = []; seen = set()
for d in sample:
    for f in d["files"]:
        if f not in seen: seen.add(f); files.append(f)
bad = [(d["path"], d["bad_uris"]) for d in sample if d["bad_uris"]]
os.makedirs(OUT, exist_ok=True)
json.dump(dict(strata=strata, total=len(sample), distinct_files=len(files), bad_uris=bad,
               hash="sha256(NFC(lower(rel path from game-assets root)))", models=sample),
          open(os.path.join(OUT, "sample.json"), "w"), indent=1, sort_keys=True)
for f in os.listdir(OUT):
    if f.startswith("stage-list-"): os.remove(os.path.join(OUT, f))
for n in range(0, len(files), 50):
    with open(os.path.join(OUT, "stage-list-%02d.txt" % (n // 50 + 1)), "w", newline="\n") as fh:
        fh.write("\n".join(WIN_ROOT + f.replace("/", "\\") for f in files[n:n + 50]) + "\n")
print(dict(strata), "total", len(sample), "files", len(files), "bad", bad)
sys.exit(1 if bad else 0)
