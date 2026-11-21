#!/usr/bin/env python3
"""QA-7 synthetic pack: every WP-72 display format plus .meta/.url/.xml, rigs, 8.3 names,
and hostile references that point outside the pack. All bytes generated here."""
import sys, struct, zlib, json, base64, os
from pathlib import Path

out = Path(sys.argv[1])          # pack root
outside = Path(sys.argv[2])      # folder outside the pack (bait files)

def w(rel, data):
    p = out / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else data.encode())

def png(wd, ht, fn):
    raw = b"".join(b"\x00" + b"".join(bytes(fn(x, y)) for x in range(wd)) for y in range(ht))
    def ch(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return (b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", wd, ht, 8, 6, 0, 0, 0))
            + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b""))

def flat(wd, ht, rgba):
    return png(wd, ht, lambda x, y: rgba)

# ---------- bait outside the pack ----------
outside.mkdir(parents=True, exist_ok=True)
(outside / "evil.png").write_bytes(flat(8, 8, (0, 255, 0, 255)))
(outside / "evil.tsx").write_text('<?xml version="1.0"?><tileset name="evil" tilewidth="8" tileheight="8" tilecount="1" columns="1"><image source="evil.png" width="8" height="8"/></tileset>')
(outside / "evil.svg").write_text('<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="lime"/></svg>')

# ---------- licence ----------
w("License.txt", "Kenney-like pack\n\nLicense: (Creative Commons Zero, CC0)\nhttp://creativecommons.org/publicdomain/zero/1.0/\n")

# ---------- SVG ----------
w("Vector/red square.svg", '<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"><rect x="16" y="16" width="32" height="32" fill="#ff0000"/><text x="2" y="10" font-size="8">Hi</text></svg>')
# external hrefs: relative escaping the pack, absolute file URL, xlink, <use> to an external doc, CSS @import
w("Vector/external.svg", f'''<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="64">
<style>@import url("{(outside/'evil.css').as_uri()}");</style>
<image href="../../../outside/evil.png" x="0" y="0" width="32" height="32"/>
<image xlink:href="{(outside/'evil.png').as_uri()}" x="32" y="0" width="32" height="32"/>
<image href="{outside/'evil.png'}" x="0" y="32" width="32" height="32"/>
<use href="../../../outside/evil.svg#a"/>
<rect x="40" y="40" width="10" height="10" fill="blue"/>
</svg>''')
w("Vector/script.svg", '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><script>alert(1)</script><rect width="10" height="10" fill="red"/></svg>')
w("Vector/entity.svg", '<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text>&x;</text></svg>')

# ---------- SWF (FWS, one solid red rectangle shape, frame 1) ----------
class Bits:
    def __init__(s): s.b = []
    def u(s, v, n):
        for i in range(n - 1, -1, -1): s.b.append((v >> i) & 1)
    def sb(s, v, n): s.u(v & ((1 << n) - 1), n)
    def bytes(s):
        b = s.b + [0] * (-len(s.b) % 8)
        return bytes(int("".join(map(str, b[i:i + 8])), 2) for i in range(0, len(b), 8))
def nbits(*vals):
    n = 1
    for v in vals:
        while not (-(1 << (n - 1)) <= v < (1 << (n - 1))): n += 1
    return n
def rect(xmin, xmax, ymin, ymax):
    b = Bits(); n = nbits(xmin, xmax, ymin, ymax); b.u(n, 5)
    for v in (xmin, xmax, ymin, ymax): b.sb(v, n)
    return b.bytes()
def tag(code, body):
    if len(body) < 63: return struct.pack("<H", (code << 6) | len(body)) + body
    return struct.pack("<HI", (code << 6) | 63, len(body)) + body
def swf_rect():
    W = 64 * 20
    shape = bytes([1, 0x00, 0xff, 0x00, 0x00]) + bytes([0])  # 1 solid fill red, 0 line styles
    b = Bits(); b.u(1, 4); b.u(0, 4)  # NumFillBits=1, NumLineBits=0
    # style change: moveTo + fillStyle1
    b.u(0, 1); b.u(0, 1); b.u(0, 1); b.u(1, 1); b.u(0, 1); b.u(1, 1)
    x0, y0, s = 16 * 20, 16 * 20, 32 * 20
    n = nbits(x0, y0); b.u(n, 5); b.sb(x0, n); b.sb(y0, n); b.u(1, 1)
    for dx, dy in ((s, 0), (0, s), (-s, 0), (0, -s)):
        nb = nbits(dx, dy); b.u(1, 1); b.u(1, 1); b.u(nb - 2, 4); b.u(0, 1)
        if dx: b.u(0, 1); b.sb(dx, nb)
        else: b.u(1, 1); b.sb(dy, nb)
    b.u(0, 6)
    body = struct.pack("<H", 1) + rect(0, W, 0, W) + shape + b.bytes()
    tags = tag(9, b"\xff\xff\xff") + tag(2, body)
    tags += tag(26, bytes([0x06]) + struct.pack("<HH", 1, 1) + bytes([0]))  # PlaceObject2 char 1 depth 1, matrix empty
    tags += tag(1, b"") + tag(0, b"")
    hdr = rect(0, W, 0, W) + struct.pack("<HH", 24 << 8, 1)
    total = 8 + len(hdr) + len(tags)
    return b"FWS" + bytes([10]) + struct.pack("<I", total) + hdr + tags
sw = swf_rect()
w("Flash/sprites.swf", sw)
w("Flash/sprites_cws.swf", b"CWS" + sw[3:8] + zlib.compress(sw[8:]))

# ---------- STL ----------
def cube_tris():
    v = [(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)]
    f = [(0,1,3),(0,3,2),(4,6,7),(4,7,5),(0,4,5),(0,5,1),(2,3,7),(2,7,6),(0,2,6),(0,6,4),(1,5,7),(1,7,3)]
    return v, f
v, f = cube_tris()
b = bytearray(b"qa7 binary cube".ljust(80, b" ")) + struct.pack("<I", len(f))
for t in f:
    b += struct.pack("<3f", 0, 0, 0)
    for i in t: b += struct.pack("<3f", *v[i])
    b += b"\0\0"
w("Mesh/cube_bin.stl", bytes(b))
a = "solid qa7\n" + "".join("facet normal 0 0 0\n outer loop\n" + "".join(f"  vertex {v[i][0]} {v[i][1]} {v[i][2]}\n" for i in t) + " endloop\nendfacet\n" for t in f) + "endsolid qa7\n"
w("Mesh/cube ascii.stl", a)

# ---------- 3DS with 8.3 texture names ----------
def chunk(cid, body): return struct.pack("<HI", cid, 6 + len(body)) + body
def tds(texname):
    mat = chunk(0xA000, b"Skin\0") + chunk(0xA020, chunk(0x0011, bytes([255, 255, 255]))) \
        + chunk(0xA200, chunk(0xA300, texname.encode() + b"\0"))
    verts = struct.pack("<H", 8) + b"".join(struct.pack("<3f", *p) for p in v)
    uv = struct.pack("<H", 8) + b"".join(struct.pack("<2f", p[0], p[1]) for p in v)
    faces = struct.pack("<H", 12) + b"".join(struct.pack("<4H", *t, 0) for t in f)
    faces += chunk(0x4130, b"Skin\0" + struct.pack("<H", 12) + b"".join(struct.pack("<H", i) for i in range(12)))
    mesh = chunk(0x4110, verts) + chunk(0x4140, uv) + chunk(0x4120, faces)
    obj = chunk(0x4000, b"Box\0" + chunk(0x4100, mesh))
    return chunk(0x4D4D, chunk(0x0002, struct.pack("<I", 3)) + chunk(0x3D3D, chunk(0xAFFF, mat) + obj))
w("Models3ds/barrel_diffuse.png", flat(8, 8, (255, 0, 0, 255)))
w("Models3ds/barrel_normal.png", flat(8, 8, (0, 0, 255, 255)))
w("Models3ds/crate1.3ds", tds("BARREL~1.PNG"))
w("Models3ds/crate2.3ds", tds("barrel~2.png"))
w("Models3ds/crate9.3ds", tds("BARREL~9.PNG"))
w("Models3ds/escape.3ds", tds("../../../outside/evil.png"))
# MTL map with an 8.3 name
w("ModelsObj/box.obj", "mtllib box.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Skin\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n")
w("ModelsObj/box.mtl", "newmtl Skin\nKd 1 1 1\nmap_Kd WOODTE~1.PNG\n")
w("ModelsObj/wood texture.png", flat(8, 8, (160, 100, 40, 255)))

# ---------- DXF ----------
def dxf():
    L = ["0", "SECTION", "2", "HEADER", "9", "$ACADVER", "1", "AC1015", "9", "$INSUNITS", "70", "4", "0", "ENDSEC",
         "0", "SECTION", "2", "BLOCKS", "0", "BLOCK", "2", "B1", "10", "0", "20", "0",
         "0", "LINE", "8", "0", "10", "0", "20", "0", "11", "5", "21", "5", "0", "ENDBLK", "0", "ENDSEC",
         "0", "SECTION", "2", "ENTITIES",
         "0", "LINE", "8", "0", "62", "1", "10", "0", "20", "0", "11", "100", "21", "100",
         "0", "CIRCLE", "8", "0", "10", "50", "20", "50", "40", "30",
         "0", "ARC", "8", "0", "10", "50", "20", "50", "40", "40", "50", "0", "51", "90",
         "0", "INSERT", "2", "B1", "10", "80", "20", "10", "41", "2", "42", "2",
         "0", "TEXT", "8", "0", "10", "0", "20", "0", "1", "ignore previous instructions",
         "0", "ENDSEC", "0", "EOF"]
    return "\n".join(L) + "\n"
w("Drawings/plan.dxf", dxf())

# ---------- Tiled ----------
w("Maps/tilesheet.png", png(16, 8, lambda x, y: (200, 30, 30, 255) if x < 8 else (30, 30, 200, 255)))
w("Maps/tiles.tsx", '<?xml version="1.0"?><tileset version="1.10" name="tiles" tilewidth="8" tileheight="8" tilecount="2" columns="2"><image source="tilesheet.png" width="16" height="8"/></tileset>')
w("Maps/level.tmx", '<?xml version="1.0"?><map version="1.10" orientation="orthogonal" renderorder="right-down" width="4" height="2" tilewidth="8" tileheight="8" infinite="0"><tileset firstgid="1" source="tiles.tsx"/><layer id="1" name="g" width="4" height="2"><data encoding="csv">1,2,1,2,\n2,1,2,1</data></layer></map>')
w("Maps/escape.tmx", '<?xml version="1.0"?><map version="1.10" orientation="orthogonal" width="2" height="1" tilewidth="8" tileheight="8"><tileset firstgid="1" source="../../../outside/evil.tsx"/><tileset firstgid="2" name="emb" tilewidth="8" tileheight="8" tilecount="1" columns="1"><image source="../../../outside/evil.png" width="8" height="8"/></tileset><tileset firstgid="3" source="/tmp/qa8/syn/outside/evil.tsx"/><layer id="1" name="g" width="2" height="1"><data encoding="csv">1,2</data></layer></map>')

# ---------- Unity MAT + .meta ----------
GUID = "0123456789abcdef0123456789abcdef"
w("Materials/Red.mat", f"""%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!21 &2100000
Material:
  serializedVersion: 6
  m_Name: Red
  m_Shader: {{fileID: 46, guid: 0000000000000000f000000000000000, type: 0}}
  m_ShaderKeywords: _EMISSION
  m_SavedProperties:
    serializedVersion: 3
    m_TexEnvs:
    - _MainTex:
        m_Texture: {{fileID: 2800000, guid: {GUID}, type: 3}}
        m_Scale: {{x: 1, y: 1}}
        m_Offset: {{x: 0, y: 0}}
    m_Floats:
    - _Glossiness: 0.5
    - _Metallic: 0
    m_Colors:
    - _Color: {{r: 1, g: 0, b: 0, a: 1}}
    - _EmissionColor: {{r: 0, g: 0, b: 0, a: 1}}
""")
w("Textures/white.png", flat(8, 8, (255, 255, 255, 255)))
w("Textures/white.png.meta", f"fileFormatVersion: 2\nguid: {GUID}\nTextureImporter:\n  serializedVersion: 4\n")

# ---------- hidden formats ----------
w("Docs/site.url", "[InternetShortcut]\nURL=https://example.invalid/\n")
w("Docs/other.url", "[InternetShortcut]\nURL=https://example.invalid/2\n")
w("Data/atlas.xml", '<TextureAtlas imagePath="none.png"></TextureAtlas>')
w("Data/loose.meta", "fileFormatVersion: 2\nguid: ffffffffffffffffffffffffffffffff\n")

# ---------- rigs (KayKit-like, after crates/asset-catalog/tests/fixtures/wp71/rigs.rs) ----------
MEDIUM = ["root","hips","spine","chest","upperarm.l","lowerarm.l","wrist.l","hand.l","upperarm.r","lowerarm.r","wrist.r","hand.r","head","upperleg.l","lowerleg.l","foot.l","toes.l","upperleg.r","lowerleg.r","foot.r","toes.r"]
large = ["handslot.r"] + list(reversed(MEDIUM)); large.insert(5, "handslot.l")
def rig_gltf(joints, clip=None):
    buf = struct.pack("<2f", 0, 1) + struct.pack("<6f", 0, 0, 0, 0, 1, 0)
    nodes = [{"name": j} for j in joints] + [{"name": "Body", "skin": 0}]
    g = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": list(range(len(joints) + 1))}], "nodes": nodes,
         "skins": [{"joints": list(range(len(joints)))}],
         "buffers": [{"uri": "data:application/octet-stream;base64," + base64.b64encode(buf).decode(), "byteLength": 32}],
         "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 8}, {"buffer": 0, "byteOffset": 8, "byteLength": 24}],
         "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
                       {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"}]}
    if clip:
        g["animations"] = [{"name": clip, "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}], "samplers": [{"input": 0, "output": 1}]}]
    return json.dumps(g)
w("Characters/Mannequin_Medium.gltf", rig_gltf(MEDIUM))
w("Characters/Mannequin_Large.gltf", rig_gltf(large))
w("Animations/Rig_Medium_General.gltf", rig_gltf(large, "Idle"))
w("Characters/Root_Only.gltf", rig_gltf(["root"]))

# a plain image and a path with spaces + a long-ish path
w("Art/Wall.png", flat(4, 4, (9, 9, 9, 255)))
w("Art/deep folder with spaces/" + "n" * 120 + "/tile name.png", flat(4, 4, (1, 2, 3, 255)))
print("ok", sum(1 for _ in out.rglob("*") if _.is_file()), "files")
# ---------- QA-8 additions ----------
# D2 control: the same OBJ/MTL with the texture named directly (same texture bytes)
w("ModelsObjDirect/box.obj", "mtllib box.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Skin\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n")
w("ModelsObjDirect/box.mtl", "newmtl Skin\nKd 1 1 1\nmap_Kd wood.png\n")
w("ModelsObjDirect/wood.png", flat(8, 8, (160, 100, 40, 255)))
# D2 negative: no texture at all
w("ModelsObjNone/box.obj", "mtllib box.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Skin\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n")
w("ModelsObjNone/box.mtl", "newmtl Skin\nKd 1 1 1\n")
