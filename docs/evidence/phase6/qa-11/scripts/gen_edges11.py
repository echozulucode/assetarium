#!/usr/bin/env python3
"""QA-11: q-swf-edges-120/edges.swf, FWS 1024 px stage, 120 frames; one filled shape with E straight edges
(a zig-zag band across the stage) placed at D depths, one depth moved per frame, so every frame draws
D x E edges (slow frames for the M2 drag probe). usage: gen_edges11.py OUT_DIR E D"""
import sys, os, struct
out, E, D = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
_argv = sys.argv; sys.argv = ["gen_pack10.py", "/tmp/qa11/throwaway/p", "/tmp/qa11/throwaway/o"]
ns = {"__name__": "gen_pack10"}; exec(open("/tmp/qa11/scripts/gen_pack10.py").read(), ns); sys.argv = _argv
tag, matrix, rect, Bits, nbits = ns["tag"], ns["matrix"], ns["rect"], ns["Bits"], ns["nbits"]
W = 1024 * 20
def zig(cid, rgb):
    b = Bits(); b.u(1, 4); b.u(0, 4)
    b.u(0, 1); b.u(0, 1); b.u(0, 1); b.u(1, 1); b.u(0, 1); b.u(1, 1)  # style change: moveto + fill0
    n = nbits(0, 0); b.u(n, 5); b.sb(0, n); b.sb(0, n); b.u(1, 1)
    half = E // 2; dx = W // half; h = W // 2
    pts = []
    for i in range(half): pts.append((dx // 2, h if i % 2 == 0 else -h)); pts.append((dx - dx // 2, 0))
    sx = sum(p[0] for p in pts); sy = sum(p[1] for p in pts)
    pts += [(0, W // 4), (-sx, 0), (0, -sy - W // 4)]
    for ddx, ddy in pts:
        nb = max(nbits(ddx, ddy), 2); b.u(1, 1); b.u(1, 1); b.u(nb - 2, 4)
        if ddx and ddy: b.u(1, 1); b.sb(ddx, nb); b.sb(ddy, nb)
        elif ddx: b.u(0, 1); b.u(0, 1); b.sb(ddx, nb)
        else: b.u(0, 1); b.u(1, 1); b.sb(ddy, nb)
    b.u(0, 6)
    return tag(2, struct.pack("<H", cid) + rect(0, W, -W, W) + bytes([1, 0x00]) + bytes(rgb) + bytes([0]) + b.bytes())
t = tag(9, b"\xff\xff\xff") + zig(1, (200, 30, 30))
for d in range(1, D + 1): t += tag(26, bytes([0x06]) + struct.pack("<HH", d, 1) + matrix(0, W // 2))
for f in range(120): t += tag(26, bytes([0x05]) + struct.pack("<H", f % D + 1) + matrix((f * 13) % 300 * 20, W // 2)) + tag(1, b"")
t += tag(0, b"")
hdr = rect(0, W, 0, W) + struct.pack("<HH", 12 << 8, 120)
fws = b"FWS" + bytes([10]) + struct.pack("<I", 8 + len(hdr) + len(t)) + hdr + t
os.makedirs(f"{out}/q-swf-edges-120", exist_ok=True); open(f"{out}/q-swf-edges-120/edges.swf", "wb").write(fws); print(len(fws))
