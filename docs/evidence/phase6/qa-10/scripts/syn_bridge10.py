#!/usr/bin/env python3
"""QA-10 bridge checks on the WP-76 synthetic pack: cards, viewer sources (timeline, alias, blend raster),
thumb frames (?f=) at 512/1024 with their 400/404 cases, views at 1024/2048, hidden formats with txt.
usage: syn_bridge10.py BASE_URL PACK_SLUG"""
import sys, json, struct, hashlib, urllib.request, urllib.error, time, zlib
B, PACK = sys.argv[1], sys.argv[2]
def post(name, body, raw=False):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST",
        headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq, timeout=120) as r:
        b = r.read()
    return b if raw else json.loads(b)
def search(q):
    b = post("search", {"q": q}, raw=True); assert b[:4] == b"ASR1"
    c, g = struct.unpack("<Iq", b[4:16]); return c, g, list(struct.unpack(f"<{(len(b)-16)//4}I", b[16:]))
def get(path):
    t = time.perf_counter()
    try:
        with urllib.request.urlopen(B + path, timeout=120) as r: st, h, b = r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e: st, h, b = e.code, dict(e.headers), e.read()
    return st, h, b, (time.perf_counter() - t) * 1000
def png_info(b):
    if b[:8] != b"\x89PNG\r\n\x1a\n": return "notpng"
    w, h = struct.unpack(">II", b[16:24]); return f"{w}x{h}"
def png_pixel(b, fx, fy):
    """RGBA at fraction (fx, fy) of a non-interlaced 8-bit RGBA/RGB PNG."""
    w, h, bd, ct = struct.unpack(">IIBB", b[16:26])
    pos, idat = 8, b""
    while pos < len(b):
        ln = struct.unpack(">I", b[pos:pos+4])[0]; t = b[pos+4:pos+8]
        if t == b"IDAT": idat += b[pos+8:pos+8+ln]
        pos += 12 + ln
    raw = zlib.decompress(idat); bpp = {6: 4, 2: 3, 0: 1, 4: 2}[ct]; stride = w * bpp
    rows = []; prev = bytearray(stride); i = 0
    for y in range(h):
        f = raw[i]; line = bytearray(raw[i+1:i+1+stride]); i += 1 + stride
        for x in range(stride):
            a = line[x-bpp] if x >= bpp else 0; up = prev[x]; c = prev[x-bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + up) & 255
            elif f == 3: line[x] = (line[x] + (a + up) // 2) & 255
            elif f == 4:
                p = a + up - c; pa, pb, pc = abs(p-a), abs(p-up), abs(p-c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        rows.append(line); prev = line
    x, y = min(w-1, int(fx*w)), min(h-1, int(fy*h))
    return tuple(rows[y][x*bpp:(x+1)*bpp])

c, g, rows = search({"query": "", "filters": {"packs": [PACK]}})
cards = post("get_cards", {"generation": g, "rows": rows})["cards"]
print(f"## search default (hidden formats default): {c} assets")
c3, g3, rows3 = search({"query": "", "filters": {"packs": [PACK], "formats": ["txt"]}})
cards3 = post("get_cards", {"generation": g3, "rows": rows3})["cards"] if c3 else []
print(f"## search formats=[txt]: {c3} {[x['handle'] for x in cards3]}")
fc = post("facet_counts", {"q": {"query": "", "filters": {"packs": [PACK]}}})
fmt = [gr for gr in fc["groups"] if gr.get("name") in ("format", "formats")]
print("## facet_counts total", fc["total"], "hiddenFormats", fc["hiddenFormats"], "hiddenExcluded", fc["hiddenExcluded"], "format group", json.dumps(fmt)[:500])
print("## cards: empty thumbVersion:", [x["handle"] for x in cards if not x["thumbVersion"]])
swf_frames = []
print("## views, viewer sources, thumbs")
for x in sorted(cards, key=lambda c: c["handle"]):
    view = post("get_asset_view", {"id": x["id"]}); v = view.get("viewer") or {}
    rv = v.get("view") or {}
    line = [x["handle"], x["kind"], ",".join(x["formats"]), "v=" + x["thumbVersion"], "viewer=" + str(v.get("kind")),
            "fmt=" + str(v.get("format"))]
    if v.get("problem"): line.append("problem=" + v["problem"])
    if rv: line.append(f"view(sizes={rv.get('sizes')},w={rv.get('width')},h={rv.get('height')},ver={rv.get('version')})")
    tl = rv.get("timeline")
    if tl: line.append(f"timeline(frames={tl['frames']},rate={tl['frameRate']},n={len(tl['sample'])},first={tl['sample'][:3]},last={tl['sample'][-2:]},sizes={tl['sizes']})"); swf_frames.append((x, tl))
    al = [f"{f.get('alias')}->{f.get('packPath')}" for f in (v.get("files") or []) if f.get("alias")]
    if al: line.append("aliases=" + ";".join(al))
    for size in (256, 1024, 2048):
        st, h, bb, ms = get(f"/thumb/{x['id']}/{size}?v={x['thumbVersion']}")
        line.append(f"{size}:{st}:{(h.get('Cache-Control') or h.get('cache-control') or '')[:9]}:{png_info(bb) if st == 200 else bb[:30]}:{hashlib.sha256(bb).hexdigest()[:8]}:{ms:.0f}ms")
    print("  ".join(line), flush=True)
    if x["handle"].endswith(("crate-b7400", "barrel-b7500z", "fence-fallback", "escape-rel", "escape-abs", "embedded", "rock-ascii")) or "blend" in ",".join(x["formats"]):
        st, h, bb, ms = get(f"/thumb/{x['id']}/256?v={x['thumbVersion']}")
        if st == 200 and png_info(bb) != "notpng":
            probes = {k: png_pixel(bb, *p) for k, p in {"c": (0.5, 0.5), "tl": (0.05, 0.05), "tr": (0.95, 0.05), "bl": (0.05, 0.95)}.items()}
            print("     probes256", x["handle"], probes)
print("## frames")
for x, tl in swf_frames:
    s = tl["sample"]
    cases = [(512, s[0]), (1024, s[0]), (512, s[len(s)//2]), (1024, s[-1]), (512, s[-1])]
    notin = next((k for k in range(1, tl["frames"] + 1) if k not in s), None)
    bad = [(256, s[0], 400), (2048, s[0], 400), (1000, s[0], 400), (512, 0, 404), (512, tl["frames"] + 1, 404),
           (512, 999999999, 404), (512, "1x", 400), (512, "", 400), (512, "-1", 400), (512, "0001", None)]
    if notin: bad.append((512, notin, 404))
    for size, f in cases:
        st, h, bb, ms = get(f"/thumb/{x['id']}/{size}?f={f}&v={x['thumbVersion']}")
        st2, h2, bb2, ms2 = get(f"/thumb/{x['id']}/{size}?f={f}&v={x['thumbVersion']}")
        cc = (h.get('Cache-Control') or h.get('cache-control') or ''); cc2 = (h2.get('Cache-Control') or h2.get('cache-control') or '')
        print(f"  {x['handle']} f={f}@{size}: {st} {png_info(bb) if st==200 else bb[:40]} {cc[:20]} {ms:.0f}ms | again {st2} {cc2[:20]} {ms2:.0f}ms same={bb==bb2} sha={hashlib.sha256(bb).hexdigest()[:8]}")
    for size, f, exp in bad:
        st, h, bb, ms = get(f"/thumb/{x['id']}/{size}?f={f}")
        print(f"  {x['handle']} f={f!r}@{size}: {st} (expect {exp}) {bb[:40]!r}")
    st, h, bb, ms = get(f"/thumb/{x['id']}/512?f={s[0]}&v=000000000000")
    print(f"  {x['handle']} wrong v: {st} {(h.get('Cache-Control') or h.get('cache-control'))}")
# frames on non-SWF / 1-frame SWF
for x in cards:
    if x["handle"].endswith(("still1", "crate-b7400", "wall", "iso")):
        st, h, bb, ms = get(f"/thumb/{x['id']}/512?f=1")
        print(f"  non-timeline {x['handle']} f=1@512: {st} {bb[:40]!r}")
# frame 1 vs thumbnail pixels (walk10)
for x, tl in swf_frames:
    a = get(f"/thumb/{x['id']}/512?f=1")[2]; b2 = get(f"/thumb/{x['id']}/512?f={tl['sample'][-1]}")[2]
    print(f"  {x['handle']} f1 probe {png_pixel(a, 0.06, 0.375) if a[:4]==b'\\x89PNG' else a[:20]} last probe {png_pixel(b2, 0.94, 0.375) if b2[:4]==b'\\x89PNG' else b2[:20]}")
