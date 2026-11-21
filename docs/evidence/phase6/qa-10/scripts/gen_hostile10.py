#!/usr/bin/env python3
"""QA-10 extra hostile inputs for the WP-76 paths, beyond the repo's pathological set: each file in
its own folder (one pack each). Uses the writers of gen_pack10.py (imported by path).
usage: gen_hostile10.py OUT_DIR"""
import sys, struct, zlib, gzip, lzma, importlib.util, os
from pathlib import Path
out = Path(sys.argv[1]); out.mkdir(parents=True, exist_ok=True)
# load the writers by running gen_pack10.py into a throwaway folder and keeping its namespace
_argv = sys.argv; sys.argv = ["gen_pack10.py", "/tmp/qa10/throwaway/p", "/tmp/qa10/throwaway/o"]
ns = {"__name__": "gen_pack10"}
exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gen_pack10.py")).read(), ns)
sys.argv = _argv
N, Arr, Name, Raw, P = ns["N"], ns["Arr"], ns["Name"], ns["Raw"], ns["P"]

def w(rel, data):
    p = out / rel; p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else data.encode())
    print(rel, len(data) if isinstance(data, bytes) else len(data.encode()), flush=True)

def fbx_scene(objs, conns):
    return [N("FBXHeaderExtension", [], [N("FBXVersion", [7500])]),
            N("GlobalSettings", [], [N("Properties70", [], [P("UpAxis", "int", 1)])]),
            N("Objects", [], objs), N("Connections", [], conns)]
def grid_geo(gid, n):
    vs = []
    for y in range(n + 1):
        for x in range(n + 1): vs += (float(x), float(y), float((x * y) % 7) * 0.1)
    pvi = []
    for y in range(n):
        for x in range(n):
            a = y * (n + 1) + x
            pvi += (a, a + 1, a + n + 2, -(a + n + 1) - 1)
    return N("Geometry", [gid, Name("Geometry|Grid"), "Mesh"], [N("Vertices", [Arr("d", vs)]), N("PolygonVertexIndex", [Arr("i", pvi)])])
def model(mid, name="M"):
    return N("Model", [mid, Name(f"Model|{name}{mid}"), "Mesh"], [N("Properties70", [], [P("Lcl Translation", "Lcl Translation", mid % 13, 0, 0)])])

which = set(sys.argv[2:]) or None
def want(k): return which is None or k in which

# ---- FBX ----
if want("fbx_tris"):
    # 1396^2 quads = 3.90M triangles (under the 4M cap), 13.6M elements (under the 20M budget)
    w("fbx_3m9_tris/grid.fbx", ns["fbx_binary"](fbx_scene([grid_geo(10, 1396), model(20)], [N("C", ["OO", 10, 20]), N("C", ["OO", 20, 0])]), 7500, True))
if want("fbx_tris_over"):
    w("fbx_4m2_tris/grid.fbx", ns["fbx_binary"](fbx_scene([grid_geo(10, 1450), model(20)], [N("C", ["OO", 10, 20]), N("C", ["OO", 20, 0])]), 7500, True))
if want("fbx_shared"):
    # one 20k-triangle geometry drawn by 100,000 models: 2e9 triangles requested
    objs = [grid_geo(10, 100)]; conns = []
    for i in range(100_000):
        objs.append(N("Model", [1000 + i, Name(f"Model|m{i}"), "Mesh"], [])); conns += [N("C", ["OO", 10, 1000 + i]), N("C", ["OO", 1000 + i, 0])]
    w("fbx_shared_geo_100k/shared.fbx", ns["fbx_binary"](fbx_scene(objs, conns), 7500, True))
if want("fbx_chain"):
    # 100,000 models in one parent chain, plus a 2-cycle, each with the same small geometry
    objs = [grid_geo(10, 1)]; conns = []
    for i in range(100_000):
        objs.append(N("Model", [1000 + i, Name(f"Model|c{i}"), "Mesh"], [N("Properties70", [], [P("Lcl Translation", "Lcl Translation", 0.01, 0, 0), P("Lcl Rotation", "Lcl Rotation", 0.1, 0.2, 0.3)])]))
        conns += [N("C", ["OO", 10, 1000 + i]), N("C", ["OO", 1000 + i, 1000 + i - 1 if i else 0])]
    conns += [N("C", ["OO", 1000, 1001])]
    w("fbx_chain_100k/chain.fbx", ns["fbx_binary"](fbx_scene(objs, conns), 7500, True))
if want("fbx_textures"):
    # 400 materials each with its own texture lookup (fetch cap 256), half pointing at a PNG bomb
    def bomb():
        wd = ht = 16384
        row = b"\x00" + b"\x00" * (wd * 4)
        c = zlib.compressobj(9)
        data = b"".join(c.compress(row) for _ in range(ht)) + c.flush()
        def ch(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
        return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", wd, ht, 8, 6, 0, 0, 0)) + ch(b"IDAT", data) + ch(b"IEND", b"")
    w("fbx_textures_400/bomb.png", bomb())
    objs = [grid_geo(10, 20), model(20)]; conns = [N("C", ["OO", 10, 20]), N("C", ["OO", 20, 0])]
    for i in range(400):
        m, t, v = 3000 + i, 5000 + i, 7000 + i
        lk = "bomb.png" if i % 2 else f"../../../../tmp/nope_{i}.png"
        objs += [N("Material", [m, Name(f"Material|m{i}"), ""], [N("Properties70", [], [P("DiffuseColor", "Color", 1, 0, 0)])]),
                 N("Texture", [t, Name(f"Texture|t{i}"), ""], [N("RelativeFilename", [lk + ("?" * (i % 3))]), N("FileName", [lk])]),
                 N("Video", [v, Name(f"Video|v{i}"), "Clip"], [N("RelativeFilename", [lk + ("?" * (i % 3))])])]
        conns += [N("C", ["OO", m, 20]), N("C", ["OP", t, m, "DiffuseColor"]), N("C", ["OO", v, t])]
    w("fbx_textures_400/tex.fbx", ns["fbx_binary"](fbx_scene(objs, conns), 7400, False))
if want("fbx_ascii_big"):
    # ASCII 7.x with 1.2M-element arrays (text parsing of the payload)
    w("fbx_ascii_big/big.fbx", ns["fbx_ascii"](fbx_scene([grid_geo(10, 300), model(20)], [N("C", ["OO", 10, 20]), N("C", ["OO", 20, 0])])))

# ---- .blend ----
if want("blend"):
    big = bytes((x * 13 + y * 7) & 255 for y in range(1024) for x in range(1024 * 4))
    raw = ns["blend_file"](("new", False, 500), (1024, 1024, big))
    w("blend_test_1024_zstd/t.blend", ns["zstd_multi"](raw))
    # gzip: 60 MiB of block data before the TEST block (the renderer reads up to 64 MiB)
    raw = ns["blend_file"](("l8", False, 300), None, extra_blocks=(("DATA", 60 * 1024 * 1024),))
    raw = raw[:-24] + ns["blend_file"](("l8", False, 300), (64, 64, bytes(64 * 64 * 4)), extra_blocks=())[12:]
    w("blend_test_after_60m_gzip/t.blend", gzip.compress(raw, 1, mtime=0))
    # zstd: 200,000 tiny frames (per-frame overhead) then the thumbnail
    small = ns["blend_file"](("l8", False, 300), (8, 8, bytes(256)))
    fr = b"".join(ns["zstd_raw_frame"](small[i:i + 1]) for i in range(len(small)))
    pad = ns["zstd_raw_frame"](b"") * 200_000
    w("blend_zstd_200k_frames/t.blend", pad + fr)

# ---- SWF ----
tag, matrix, rect, square_shape = ns["tag"], ns["matrix"], ns["rect"], ns["square_shape"]
def fws(tags, nframes, W=128):
    hdr = rect(0, W * 20, 0, W * 20) + struct.pack("<HH", 24 << 8, min(nframes, 65535))
    return b"FWS" + bytes([10]) + struct.pack("<I", 8 + len(hdr) + len(tags)) + hdr + tags
if want("swf"):
    # 65,535 frames, 3 Modify tags each: the last frames need > 200,000 replayed tags
    t = tag(9, b"\xff\xff\xff") + square_shape(1, (255, 0, 0)) + tag(26, bytes([0x06]) + struct.pack("<HH", 1, 1) + matrix(0, 0))
    for d in (2, 3): t += tag(26, bytes([0x06]) + struct.pack("<HH", d, 1) + matrix(0, 0))
    for f in range(65535):
        for d in (1, 2, 3): t += tag(26, bytes([0x05]) + struct.pack("<H", d) + matrix((f % 100) * 20, d * 200))
        t += tag(1, b"")
    t += tag(0, b"")
    s = fws(t, 65535)
    w("swf_65535_frames_3mods/a.swf", s)
    # same, LZMA
    comp = lzma.compress(s[8:], format=lzma.FORMAT_ALONE)
    w("swf_65535_frames_zws/a.swf", b"ZWS" + bytes([13]) + s[4:8] + struct.pack("<I", len(comp) - 13) + comp[:5] + comp[13:])
    # nested sprites 10 deep, each 1000 frames of Modify; root 2000 frames
    defs = square_shape(1, (0, 200, 0))
    child = 1
    for lvl in range(10):
        sid = 100 + lvl
        body = struct.pack("<HH", sid, 1000) + tag(26, bytes([0x06]) + struct.pack("<HH", 1, child) + matrix(10, 10))
        for f in range(1000): body += tag(26, bytes([0x05]) + struct.pack("<H", 1) + matrix(f % 50, 10)) + tag(1, b"")
        body += tag(0, b"")
        defs += tag(39, body); child = sid
    t = tag(9, b"\xff\xff\xff") + defs + tag(26, bytes([0x06]) + struct.pack("<HH", 1, child) + matrix(0, 0))
    t += tag(1, b"") * 2000 + tag(0, b"")
    w("swf_nested_sprites_10/a.swf", fws(t, 2000))
    # ZWS at the cap: 128 MiB - 8 of zeros (decode cost and peak memory)
    body = bytes(128 * 1024 * 1024 - 8)
    hdr_body = rect(0, 2560, 0, 2560) + struct.pack("<HH", 24 << 8, 2) + tag(9, b"\xff\xff\xff") + square_shape(1, (255, 0, 0)) + tag(26, bytes([0x06]) + struct.pack("<HH", 1, 1) + matrix(0, 0)) + tag(1, b"") + tag(1, b"") + tag(0, b"")
    body = hdr_body + bytes(len(body) - len(hdr_body))
    comp = lzma.compress(body, format=lzma.FORMAT_ALONE, preset=1)
    w("swf_zws_128mib/a.swf", b"ZWS" + bytes([13]) + struct.pack("<I", len(body) + 8) + struct.pack("<I", len(comp) - 13) + comp[:5] + comp[13:])
    # morph shape with 50,000 edge records per side, 120 frames with different ratios
    def morph(n):
        b = ns["Bits"](); b.u(1, 4); b.u(0, 4)
        b.u(0, 1); b.u(0, 1); b.u(0, 1); b.u(1, 1); b.u(0, 1); b.u(1, 1); b.u(2, 5); b.sb(0, 2); b.sb(0, 2); b.u(1, 1)
        for i in range(n):
            dx = 20 if i % 2 == 0 else -20 if i % 4 == 1 else 0
            b.u(1, 1); b.u(1, 1); b.u(4, 4); b.u(1, 1); b.sb(20, 6); b.sb(1 if i % 2 else -1, 6)
        b.u(0, 6)
        edges = b.bytes()
        b2 = ns["Bits"](); b2.u(0, 4); b2.u(0, 4)  # end edges: no style bits
        b2.u(0, 1); b2.u(0, 1); b2.u(0, 1); b2.u(0, 1); b2.u(0, 1); b2.u(1, 1); b2.u(2, 5); b2.sb(1, 2); b2.sb(1, 2)
        for i in range(n):
            b2.u(1, 1); b2.u(1, 1); b2.u(4, 4); b2.u(1, 1); b2.sb(-20, 6); b2.sb(1, 6)
        b2.u(0, 6)
        end_edges = b2.bytes()
        fills = bytes([1, 0x00, 255, 0, 0, 255, 0, 0, 255, 255]) + bytes([0])
        r = rect(0, 2560, 0, 2560)
        body = struct.pack("<H", 1) + r + r
        rest = fills + edges
        body += struct.pack("<I", len(rest)) + rest + end_edges
        return tag(46, body)
    t = tag(9, b"\xff\xff\xff") + morph(50_000) + tag(26, bytes([0x16]) + struct.pack("<HH", 1, 1) + matrix(0, 0) + struct.pack("<H", 0)) + tag(1, b"")
    for f in range(1, 120):
        t += tag(26, bytes([0x11]) + struct.pack("<H", 1) + struct.pack("<H", f * 550)) + tag(1, b"")
    t += tag(0, b"")
    w("swf_morph_50k/a.swf", fws(t, 120))

# ---- TMX with real tiles ----
if want("tmx"):
    iso = ns["png"](128, 32, lambda x, y: (200, 50, 50, 255) if (x // 64) == 0 else (50, 50, 200, 255))
    import base64
    def b64z(cells): return base64.b64encode(zlib.compress(cells)).decode()
    for orient, extra, tw, th in (("isometric", "", 64, 32), ("staggered", 'staggeraxis="x" staggerindex="even"', 64, 32),
                                  ("hexagonal", 'staggeraxis="y" staggerindex="odd" hexsidelength="12"', 64, 32)):
        n = 2048
        cells = struct.pack("<I", 1) * 1 + b"".join(struct.pack("<I", 1 + (i & 1) | (0x80000000 if i % 3 == 0 else 0)) for i in range(n * n - 1))
        data = b64z(cells)
        layers = "".join(f'<layer name="l{k}" width="{n}" height="{n}" offsetx="{k*3}" offsety="-{k}"><data encoding="base64" compression="zlib">{data}</data></layer>' for k in range(4))
        m = (f'<?xml version="1.0"?><map version="1.10" orientation="{orient}" {extra} width="{n}" height="{n}" tilewidth="{tw}" tileheight="{th}">'
             f'<tileset firstgid="1" name="t" tilewidth="64" tileheight="32" tilecount="2" columns="2"><tileoffset x="3" y="-2"/><image source="t.png" width="128" height="32"/></tileset>'
             f'{layers}</map>')
        d = f"tmx_{orient}_2048x4_real"
        w(f"{d}/t.png", iso); w(f"{d}/map.tmx", m)
    # infinite isometric with 4096 chunks of 16x16 spread far apart
    chunks = "".join(f'<chunk x="{(i % 64) * 1000 - 32000}" y="{(i // 64) * 1000 - 32000}" width="16" height="16">' + ",".join(["1"] * 256) + "</chunk>" for i in range(4096))
    m = (f'<?xml version="1.0"?><map version="1.10" orientation="isometric" width="16" height="16" tilewidth="64" tileheight="32" infinite="1">'
         f'<tileset firstgid="1" name="t" tilewidth="64" tileheight="32" tilecount="2" columns="2"><image source="t.png" width="128" height="32"/></tileset>'
         f'<layer name="a" width="16" height="16"><data encoding="csv">{chunks}</data></layer></map>')
    w("tmx_iso_infinite_far/t.png", iso); w("tmx_iso_infinite_far/map.tmx", m)

# ---- binary DXF near the pair limit ----
if want("dxf"):
    SENT, enc_val = ns["SENT"], ns["enc_val"]
    b = bytearray(SENT)
    def pr(c, v): b.extend(struct.pack("<H", c)); b.extend(enc_val(c, v))
    pr(0, "SECTION"); pr(2, "ENTITIES")
    for i in range(180_000):  # 11 pairs each: 1.98M pairs
        pr(0, "LINE"); pr(8, "0"); pr(62, 1); pr(10, float(i % 997)); pr(20, float(i % 991)); pr(30, 0.0)
        pr(11, float((i * 7) % 997)); pr(21, float((i * 13) % 991)); pr(31, 0.0); pr(370, 5); pr(6, "CONTINUOUS")
    pr(0, "ENDSEC"); pr(0, "EOF")
    w("dxf_bin_1m98_pairs/a.dxf", bytes(b))
    # 1-byte codes, 255-escaped codes everywhere
    b = bytearray(SENT)
    def pr1(c, v): b.extend(bytes([c]) if c < 255 else b"\xff" + struct.pack("<H", c)); b.extend(enc_val(c, v))
    pr1(0, "SECTION"); pr1(2, "ENTITIES")
    for i in range(100_000):
        pr1(0, "CIRCLE"); pr1(8, "0"); pr1(10, float(i % 500)); pr1(20, float(i % 400)); pr1(40, float(1 + i % 50)); pr1(1071, i); pr1(1000, "x" * 40)
    pr1(0, "ENDSEC"); pr1(0, "EOF")
    w("dxf_bin_r12_escapes/a.dxf", bytes(b))
print("done")
