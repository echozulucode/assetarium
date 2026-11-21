#!/usr/bin/env python3
"""QA-10 extra inputs written inline during the run, collected here for repro (same code):
  q-fbx-worst          1000x1000 vertices, 3.99M triangles, ByVertice normals: 17.97M elements (< 20M), < 4M triangles
  q-fbx-overdraw       6.6 KB: 200,000 triangles, two full-viewport halves repeated (zlib arrays)
  q-fbx-overdraw-3m9   114 KB: the same with 3.9M triangles
  q-fbx-texbomb        cube whose texture is a 16384x16384 PNG (1 MB)
  q-stl-overdraw       binary STL with the same 200,000 overlapping triangles (pre-WP-76 rasterizer control)
  q-tmx-tall-tiles     isometric 2048x2048, 4 layers, 64x32 cells drawing 64x4096 tiles
usage: gen_extra10.py HPACKS_DIR   (needs gen_pack10.py beside it; the bomb comes from gen_hostile10.py fbx_textures)"""
import sys, os, array, struct, zlib, base64
out = sys.argv[1]
_argv = sys.argv; sys.argv = ["gen_pack10.py", "/tmp/qa10/throwaway/p", "/tmp/qa10/throwaway/o"]
ns = {"__name__": "gen_pack10"}
exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gen_pack10.py")).read(), ns)
sys.argv = _argv
N, Arr, Name = ns["N"], ns["Arr"], ns["Name"]
def w(rel, b):
    p = os.path.join(out, rel); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "wb").write(b); print(rel, len(b))
def scene(geo):
    return [N("FBXHeaderExtension", [], [N("FBXVersion", [7500])]), N("Objects", [], [geo, N("Model", [20, Name("Model|M"), "Mesh"], [])]),
            N("Connections", [], [N("C", ["OO", 10, 20]), N("C", ["OO", 20, 0])])]
# worst case under the caps
n = 1000; vs = array.array("d"); nr = array.array("d")
for y in range(n):
    for x in range(n): vs.extend((x, y, (x * y) % 5 * 0.1)); nr.extend((0.0, 0.0, 1.0))
pvi = array.array("i"); q = 0; target = 3_990_000
while len(pvi) < target * 3:
    y, x = divmod(q % ((n - 1) * (n - 1)), n - 1); a = y * n + x; q += 1
    pvi.extend((a, a + 1, -(a + n) - 1)); pvi.extend((a + 1, a + n + 1, -(a + n) - 1))
pvi = pvi[:target * 3]
w("q-fbx-worst/worst.fbx", ns["fbx_binary"](scene(N("Geometry", [10, Name("Geometry|W"), "Mesh"], [N("Vertices", [Arr("d", vs)]), N("PolygonVertexIndex", [Arr("i", pvi)]),
    N("LayerElementNormal", [0], [N("MappingInformationType", ["ByVertice"]), N("ReferenceInformationType", ["Direct"]), N("Normals", [Arr("d", nr)])])])), 7500, True))
# overdraw
quad = array.array("d", [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0])
for name, T in (("q-fbx-overdraw/od.fbx", 200_000), ("q-fbx-overdraw-3m9/od.fbx", 3_900_000)):
    p = array.array("i")
    for i in range(T): p.extend((0, 1, -3) if i % 2 == 0 else (0, 2, -4))
    w(name, ns["fbx_binary"](scene(N("Geometry", [10, Name("Geometry|O"), "Mesh"], [N("Vertices", [Arr("d", quad)]), N("PolygonVertexIndex", [Arr("i", p)])])), 7500, True))
# texture bomb (needs bomb.png from gen_hostile10.py fbx_textures, copied beside it)
w("q-fbx-texbomb/crate.fbx", ns["fbx_binary"](ns["cube_scene"]("bomb.png", None), 7400, False))
# STL control
b = bytearray(b"qa10 overdraw".ljust(80, b" ")) + struct.pack("<I", 200_000)
t1 = struct.pack("<3f", 0, 0, 1) + struct.pack("<9f", -1, -1, 0, 1, -1, 0, 1, 1, 0) + b"\0\0"
t2 = struct.pack("<3f", 0, 0, 1) + struct.pack("<9f", -1, -1, 0, 1, 1, 0, -1, 1, 0) + b"\0\0"
for i in range(200_000): b += t1 if i % 2 == 0 else t2
w("q-stl-overdraw/od.stl", bytes(b))
# TMX tall tiles
w("q-tmx-tall-tiles/t.png", ns["png"](128, 4096, lambda x, y: (200, (y // 16) % 256, 60, 255)))
n = 2048; data = base64.b64encode(zlib.compress(struct.pack("<I", 1) * (n * n))).decode()
layers = "".join(f'<layer name="l{k}" width="{n}" height="{n}"><data encoding="base64" compression="zlib">{data}</data></layer>' for k in range(4))
w("q-tmx-tall-tiles/map.tmx", (f'<?xml version="1.0"?><map version="1.10" orientation="isometric" width="{n}" height="{n}" tilewidth="64" tileheight="32">'
   f'<tileset firstgid="1" name="t" tilewidth="64" tileheight="4096" tilecount="2" columns="2"><image source="t.png" width="128" height="4096"/></tileset>{layers}</map>').encode())
