#!/usr/bin/env python3
"""QA-8: the FE-7 hostile recipes rebuilt independently from the review text (fe-7-review.md,
'Reproduction notes'), plus variants aimed at the WP-74A bounds. One folder per file (one pack each)."""
import sys, struct, zlib, base64
from pathlib import Path
out = Path(sys.argv[1])
def w(name, data):
    d = out / name.rsplit(".", 1)[0].replace(".", "_"); d.mkdir(parents=True, exist_ok=True)
    (d / name).write_bytes(data if isinstance(data, bytes) else data.encode())
def png_solid(wd, ht, rgba, level=6):
    row = b"\x00" + bytes(rgba) * wd
    co = zlib.compressobj(level); idat = b"".join(co.compress(row) for _ in range(ht)) + co.flush()
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", wd, ht, 8, 6, 0, 0, 0)) + ch(b"IDAT", idat) + ch(b"IEND", b"")
# ---- DXF fan-out (H1a, H1b, variants) ----
def fanout(b0, levels=5, per=10):
    f = ["0", "SECTION", "2", "BLOCKS"] + b0
    for l in range(1, levels + 1):
        f += ["0", "BLOCK", "2", f"B{l}", "10", "0", "20", "0"]
        for k in range(per): f += ["0", "INSERT", "2", f"B{l-1}", "10", str(k), "20", "0"]
        f += ["0", "ENDBLK"]
    f += ["0", "ENDSEC", "0", "SECTION", "2", "ENTITIES", "0", "INSERT", "2", f"B{levels}", "10", "0", "20", "0", "0", "ENDSEC", "0", "EOF"]
    return "\n".join(f) + "\n"
b0 = ["0", "BLOCK", "2", "B0", "10", "0", "20", "0", "0", "LWPOLYLINE", "8", "0", "90", "100000", "70", "0"]
for i in range(100000): b0 += ["10", str(i), "20", str(i % 7)]
w("qa8_h1a_polyline.dxf", fanout(b0 + ["0", "ENDBLK"]))
b0 = ["0", "BLOCK", "2", "B0", "10", "0", "20", "0", "0", "LINE", "8", "0"] + ["999", "x"] * 1000000 + ["10", "0", "20", "0", "11", "1", "21", "1", "0", "ENDBLK"]
w("qa8_h1b_comments.dxf", fanout(b0))
# variant: SPLINE with 10,000 control points visited 10^5 times
b0 = ["0", "BLOCK", "2", "B0", "10", "0", "20", "0", "0", "SPLINE", "8", "0", "71", "3", "72", str(10000 + 4), "73", "10000"]
for k in range(10000 + 4): b0 += ["40", str(min(max(k - 3, 0), 10000 - 3))]
for i in range(10000): b0 += ["10", str(i), "20", str((i * 37) % 101), "30", "0"]
w("qa8_h1_spline_fanout.dxf", fanout(b0 + ["0", "ENDBLK"]))
# variant: MINSERT 100x100 at each of 3 levels (10^12 nominal) of a CIRCLE
f = ["0", "SECTION", "2", "BLOCKS", "0", "BLOCK", "2", "C0", "10", "0", "20", "0", "0", "CIRCLE", "10", "0", "20", "0", "40", "1", "0", "ENDBLK"]
for l in range(1, 4):
    f += ["0", "BLOCK", "2", f"C{l}", "10", "0", "20", "0", "0", "INSERT", "2", f"C{l-1}", "10", "0", "20", "0", "70", "100", "71", "100", "44", "3", "45", "3", "0", "ENDBLK"]
f += ["0", "ENDSEC", "0", "SECTION", "2", "ENTITIES", "0", "INSERT", "2", "C3", "10", "0", "20", "0", "70", "100", "71", "100", "44", "9", "45", "9", "0", "ENDSEC", "0", "EOF"]
w("qa8_h1_minsert_circles.dxf", "\n".join(f) + "\n")
# ---- 3DS (H2 and a variant) ----
def chunk(cid, body): return struct.pack("<HI", cid, 6 + len(body)) + body
for n, tag in ((1_000_000, "1m"), (3_000_000, "3m")):
    w(f"qa8_h2_empty_trimesh_{tag}.3ds", chunk(0x4D4D, chunk(0x3D3D, chunk(0x4000, b"O" * 255 + b"\0" + bytes([0x00, 0x41, 0x06, 0, 0, 0]) * n))))
# variant: 1M TriMesh chunks each with a zero-vertex 0x4110 (a data chunk, so a Mesh would be created)
one = chunk(0x4100, chunk(0x4110, struct.pack("<H", 0)))
w("qa8_h2_trimesh_with_vertex_chunk.3ds", chunk(0x4D4D, chunk(0x3D3D, chunk(0x4000, b"O" * 255 + b"\0" + one * 700_000))))
# ---- SVG (H3 and variants) ----
big = base64.b64encode(png_solid(4000, 4000, (200, 30, 30, 255), level=1)).decode()
head = '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100">'
for n in (1, 50, 19000):
    w(f"qa8_h3_use_{n}.svg", head + f'<defs><image id="i" width="100" height="100" xlink:href="data:image/png;base64,{big}"/></defs>' + '<use xlink:href="#i"/>' * n + "</svg>")
# variant: one image inside a <pattern> filled over the canvas, and an <feImage> filter referencing it, used 5,000 times
w("qa8_h3_pattern_feimage.svg", head + f'<defs><image id="i" width="100" height="100" xlink:href="data:image/png;base64,{big}"/>'
  '<pattern id="p" width="1" height="1" patternUnits="userSpaceOnUse"><use xlink:href="#i" transform="scale(0.01)"/></pattern>'
  '<filter id="f"><feImage xlink:href="#i"/></filter><rect id="r" width="100" height="100" fill="url(#p)" filter="url(#f)"/></defs>'
  + '<use xlink:href="#r"/>' * 5000 + "</svg>")
# variant: 200 distinct 2000x2000 images (each 1 instantiation)
imgs = "".join(f'<image x="{k%10}" y="{k//10}" width="10" height="10" xlink:href="data:image/png;base64,{base64.b64encode(png_solid(2000, 2000, (k, 0, 0, 255), level=9)).decode()}"/>' for k in range(200))
w("qa8_h3_200_distinct.svg", head + imgs + "</svg>")
# ---- SWF (M1, rebuilt with a hand-written writer) ----
class Bits:
    def __init__(s): s.b = []
    def u(s, v, n):
        for i in range(n - 1, -1, -1): s.b.append((v >> i) & 1)
    def sb(s, v, n): s.u(v & ((1 << n) - 1), n)
    def bytes(s):
        b = s.b + [0] * (-len(s.b) % 8); return bytes(int("".join(map(str, b[i:i + 8])), 2) for i in range(0, len(b), 8))
def nbits(*vals):
    n = 1
    for v in vals:
        while not (-(1 << (n - 1)) <= v < (1 << (n - 1))): n += 1
    return n
def rect(a, b, c, d):
    x = Bits(); n = nbits(a, b, c, d); x.u(n, 5)
    for v in (a, b, c, d): x.sb(v, n)
    return x.bytes()
def tag(code, body):
    return struct.pack("<H", (code << 6) | len(body)) + body if len(body) < 63 else struct.pack("<HI", (code << 6) | 63, len(body)) + body
def place(cid, depth): return tag(26, bytes([0x06]) + struct.pack("<HH", depth, cid) + bytes([0]))  # PlaceObject2: HasCharacter|HasMatrix, identity
def swf(stage_px, shape_body, sprites, top):
    W = stage_px * 20
    tags = shape_body
    for sid, child, n in sprites:
        inner = b"".join(place(child, d) for d in range(1, n + 1)) + tag(1, b"") + tag(0, b"")
        tags += tag(39, struct.pack("<HH", sid, 1) + inner)
    tags += place(top, 1) + tag(1, b"") + tag(0, b"")
    hdr = rect(0, W, 0, W) + struct.pack("<HH", 24 << 8, 1)
    return b"FWS" + bytes([10]) + struct.pack("<I", 8 + len(hdr) + len(tags)) + hdr + tags
def shape3_rect(px, rgba, line_w=0):
    W = px * 20
    styles = bytes([1, 0x00]) + bytes(rgba)
    styles += (bytes([1]) + struct.pack("<H", line_w) + bytes(rgba)) if line_w else bytes([0])
    b = Bits(); b.u(1, 4); b.u(1 if line_w else 0, 4)
    b.u(0, 1); b.u(0, 1); b.u(1 if line_w else 0, 1); b.u(1, 1); b.u(0, 1); b.u(1, 1)  # flags: LineStyle?, FillStyle1, MoveTo
    n = nbits(0, 0); b.u(n, 5); b.sb(0, n); b.sb(0, n)
    b.u(1, 1)
    if line_w: b.u(1, 1)
    for dx, dy in ((W, 0), (0, W), (-W, 0), (0, -W)):
        nb = nbits(dx, dy); b.u(1, 1); b.u(1, 1); b.u(nb - 2, 4); b.u(0, 1)
        if dx: b.u(0, 1); b.sb(dx, nb)
        else: b.u(1, 1); b.sb(dy, nb)
    b.u(0, 6)
    return tag(32, struct.pack("<H", 1) + rect(0, W, 0, W) + styles + b.bytes())
w("qa8_m1_overdraw.swf", swf(400, shape3_rect(400, (255, 0, 0, 128)), [(2, 1, 140), (3, 2, 140)], 3))
# variant: stroked rectangle with a 1000 px line, 19,600 draws
w("qa8_m1_strokes.swf", swf(400, shape3_rect(400, (0, 0, 255, 128), line_w=20000), [(2, 1, 140), (3, 2, 140)], 3))
# variant: 3 sprite levels of 27 (19,683 draws), stage 16,000 px
w("qa8_m1_bigstage.swf", swf(16000, shape3_rect(16000, (0, 255, 0, 128)), [(2, 1, 27), (3, 2, 27), (4, 3, 27)], 4))
# ---- TMX (L1, L2) ----
w("qa8_l1_data_outside_layer.tmx", '<map version="1.10" orientation="orthogonal" width="2" height="1" tilewidth="8" tileheight="8"><x><layer width="2" height="1"><data encoding="csv">1,1</data></layer></x></map>')
w("qa8_l2_open_4900000.tmx", '<map width="1" height="1" tilewidth="8" tileheight="8">' + "<a>" * 4_900_000)
# ---- STL (L3: the review's 5,000,000-triangle binary STL, 250 MB) ----
n = 5_000_000
p = out / "qa8_l3_binary_5000000"; p.mkdir(parents=True, exist_ok=True)
with open(p / "qa8_l3_binary_5000000.stl", "wb") as fh:
    fh.write(b"\0" * 80 + struct.pack("<I", n))
    for base in range(0, n, 100000):
        buf = bytearray()
        for i in range(base, min(n, base + 100000)):
            x, y = float(i % 1000), float(i // 1000)
            buf += struct.pack("<12fH", 0, 0, 0, x, y, 0, x + .9, y, 0, x, y + .9, float(i % 3), 0)
        fh.write(buf)
print("ok")
