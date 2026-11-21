#!/usr/bin/env python3
"""QA-10 pixel probes through the bridge: FBX thumbnails (texture colours), .blend raster (corner flip),
SWF frames (square position moves, colour replaced mid-timeline), TMX iso diamond probes, DXF r12/r2000/ascii
pixel equality. usage: probes10.py BASE_URL PACK"""
import sys, io, json, struct, urllib.request, urllib.error
from PIL import Image
B, PACK = sys.argv[1], sys.argv[2]
def post(name, body, raw=False):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST",
        headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq, timeout=120) as r: b = r.read()
    return b if raw else json.loads(b)
def img(path):
    with urllib.request.urlopen(B + path, timeout=120) as r: return Image.open(io.BytesIO(r.read())).convert("RGBA"), r.headers.get("content-type")
b = post("search", {"q": {"query": "", "filters": {"packs": [PACK]}}}, raw=True)
c, g = struct.unpack("<Iq", b[4:16]); rows = list(struct.unpack(f"<{c}I", b[16:]))
cards = {x["handle"].split("/")[-1]: x for x in post("get_cards", {"generation": g, "rows": rows})["cards"]}
def dominant(im):
    """most common opaque colour, quantized to 32 levels"""
    from collections import Counter
    cnt = Counter()
    for p in im.getdata():
        if p[3] > 200: cnt[tuple(v // 32 * 32 for v in p[:3])] += 1
    return cnt.most_common(2), sum(cnt.values())
print("## FBX 256 thumbnails: dominant opaque colours (quantized) and opaque pixel count")
for h in ("crate_b7400", "barrel_b7500z", "rock_ascii", "fence_fallback", "escape_rel", "escape_abs", "escape_dotdot_deep", "embedded", "tree"):
    x = cards[h]; im, ct = img(f"/thumb/{x['id']}/256?v={x['thumbVersion']}")
    print(f"  {h:20s} {ct} {im.size} {dominant(im)}")
print("## .blend 1024 view: corners (expect TL red, TR green, BL blue, BR yellow)")
for h in [k for k in cards if k.startswith(("v300", "v279", "v0500"))]:
    x = cards[h]; im, ct = img(f"/thumb/{x['id']}/1024?v={x['thumbVersion']}")
    w, hh = im.size
    print(f"  {h:18s} {ct} {im.size} TL{im.getpixel((5, 5))[:3]} TR{im.getpixel((w-6, 5))[:3]} BL{im.getpixel((5, hh-6))[:3]} BR{im.getpixel((w-6, hh-6))[:3]}")
print("## SWF frames 512: red/blue square x position (centroid of non-white pixels) per sampled frame")
for h in ("walk10", "walk10_lzma", "walk200"):
    x = cards[h]; v = post("get_asset_view", {"id": x["id"]})["viewer"]["view"]["timeline"]["sample"]
    pts = []
    for f in (v[:3] + v[len(v)//2 - 1: len(v)//2 + 2] + v[-2:]):
        im, ct = img(f"/thumb/{x['id']}/512?f={f}")
        xs = [(i % 512, p) for i, p in enumerate(im.getdata()) if p[3] > 200 and (p[0] < 200 or p[2] < 200)]
        cx = round(sum(i for i, _ in xs) / max(1, len(xs))); col = "red" if xs and xs[len(xs)//2][1][0] > 200 else "blue" if xs else "none"
        pts.append(f"f{f}:x{cx}:{col}")
    print(f"  {h}: " + " ".join(pts))
print("## TMX iso 1024: probes")
x = cards["iso"]; im, ct = img(f"/thumb/{x['id']}/1024?v={x['thumbVersion']}")
w, hh = im.size
for name, (fx, fy) in {"top-centre": (0.5, 0.06), "left-mid": (0.03, 0.5), "corner-TL": (0.02, 0.02), "centre": (0.5, 0.5), "right-mid": (0.97, 0.5), "bottom-centre": (0.5, 0.94)}.items():
    print(f"  {name}: {im.getpixel((int(fx*(w-1)), int(fy*(hh-1))))}")
print("## DXF views identical across encodings (2048)")
hs = {}
for h in ("plan_ascii", "plan_r12", "plan_r2000"):
    x = cards[h]; im, ct = img(f"/thumb/{x['id']}/2048?v={x['thumbVersion']}"); hs[h] = im.tobytes()
print("  r12==ascii", hs["plan_r12"] == hs["plan_ascii"], " r2000==ascii", hs["plan_r2000"] == hs["plan_ascii"])
