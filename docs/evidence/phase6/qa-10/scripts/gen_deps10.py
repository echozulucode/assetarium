#!/usr/bin/env python3
"""QA-10 (from QA-8 gen_deps.py, plus FBX-only assets as a sixth type, since FBX is a dependency format in WP-76): a pack of dependency-format assets (OBJ+MTL with 8.3 maps, 3DS with 8.3 textures, TMX+TSX,
Unity MAT+.meta, glTF) to time get_cards on the batched (non-snapshot) version path. Generated."""
import sys, struct, zlib, json, base64
from pathlib import Path
out = Path(sys.argv[1]); n = int(sys.argv[2])
def w(rel, data):
    p = out / rel; p.parent.mkdir(parents=True, exist_ok=True)
    p.write_bytes(data if isinstance(data, bytes) else data.encode())
def png(r, g, b):
    raw = b"".join(b"\x00" + bytes([r, g, b, 255]) * 4 for _ in range(4))
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", 4, 4, 8, 6, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")
def chunk(cid, body): return struct.pack("<HI", cid, 6 + len(body)) + body
v = [(x, y, z) for x in (0, 1) for y in (0, 1) for z in (0, 1)]
f = [(0,1,3),(0,3,2),(4,6,7),(4,7,5),(0,4,5),(0,5,1),(2,3,7),(2,7,6),(0,2,6),(0,6,4),(1,5,7),(1,7,3)]
def tds(tex, i):
    mat = chunk(0xA000, b"Skin\0") + chunk(0xA020, chunk(0x0011, bytes([i % 256, 255, 255]))) + chunk(0xA200, chunk(0xA300, tex.encode() + b"\0"))
    verts = struct.pack("<H", 8) + b"".join(struct.pack("<3f", *p) for p in v)
    uv = struct.pack("<H", 8) + b"".join(struct.pack("<2f", p[0], p[1]) for p in v)
    faces = struct.pack("<H", 12) + b"".join(struct.pack("<4H", *t, 0) for t in f)
    faces += chunk(0x4130, b"Skin\0" + struct.pack("<H", 12) + b"".join(struct.pack("<H", k) for k in range(12)))
    mesh = chunk(0x4110, verts) + chunk(0x4140, uv) + chunk(0x4120, faces)
    return chunk(0x4D4D, chunk(0x0002, struct.pack("<I", 3)) + chunk(0x3D3D, chunk(0xAFFF, mat) + chunk(0x4000, f"Box{i}\0".encode() + chunk(0x4100, mesh))))
def gltf(i):
    buf = struct.pack("<9f", 0, 0, 0, 1, 0, 0, 0, 1, 0)
    return json.dumps({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": f"n{i}"}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"uri": "data:application/octet-stream;base64," + base64.b64encode(buf).decode(), "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]}]})
import os
_argv = sys.argv; sys.argv = ["gen_pack10.py", "/tmp/qa10/throwaway/p", "/tmp/qa10/throwaway/o"]
FB = {"__name__": "gen_pack10"}
exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gen_pack10.py")).read(), FB)
sys.argv = _argv
for i in range(n):
    k = i % 6; d = f"t{k}/g{i // 6 // 100:03d}/i{i:06d}"
    c = (i % 256, (i * 7) % 256, (i * 13) % 256)
    if k == 0:
        w(f"{d}/crate{i}.obj", f"mtllib crate{i}.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nusemtl Skin\nf 1/1 2/2 3/3\n")
        w(f"{d}/crate{i}.mtl", "newmtl Skin\nKd 1 1 1\nmap_Kd WOODTE~1.PNG\n")
        w(f"{d}/wood texture.png", png(*c))
    elif k == 1:
        w(f"{d}/barrel{i}.3ds", tds("BARREL~1.PNG", i)); w(f"{d}/barrel_diffuse.png", png(*c))
    elif k == 2:
        w(f"{d}/sheet.png", png(*c))
        w(f"{d}/tiles.tsx", '<?xml version="1.0"?><tileset version="1.10" name="t" tilewidth="2" tileheight="2" tilecount="4" columns="2"><image source="sheet.png" width="4" height="4"/></tileset>')
        w(f"{d}/level{i}.tmx", '<?xml version="1.0"?><map version="1.10" orientation="orthogonal" width="2" height="2" tilewidth="2" tileheight="2"><tileset firstgid="1" source="tiles.tsx"/><layer id="1" name="g" width="2" height="2"><data encoding="csv">1,2,3,' + str(1 + i % 4) + '</data></layer></map>')
    elif k == 3:
        guid = f"{i:032x}"
        w(f"{d}/Mat{i}.mat", f"%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!21 &2100000\nMaterial:\n  serializedVersion: 6\n  m_Name: Mat{i}\n  m_Shader: {{fileID: 46, guid: 0000000000000000f000000000000000, type: 0}}\n  m_SavedProperties:\n    serializedVersion: 3\n    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {{fileID: 2800000, guid: {guid}, type: 3}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n    m_Floats:\n    - _Glossiness: 0.5\n    m_Colors:\n    - _Color: {{r: 1, g: {(i%100)/100}, b: 0, a: 1}}\n")
        w(f"{d}/tex{i}.png", png(*c)); w(f"{d}/tex{i}.png.meta", f"fileFormatVersion: 2\nguid: {guid}\nTextureImporter:\n  serializedVersion: 4\n")
    elif k == 4:
        w(f"{d}/model{i}.gltf", gltf(i))
    else:
        top = FB["cube_scene"]("WOODTE~1.PNG" if i % 2 else "../Textures/wood.png", None, color=(c[0] / 255, c[1] / 255, c[2] / 255))
        w(f"{d}/prop{i}.fbx", FB["fbx_binary"](top, 7400 if i % 2 else 7500, bool(i % 3)))
        w(f"{d}/wood texture.png", png(*c))
print("ok", n)
