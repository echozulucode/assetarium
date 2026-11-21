#!/usr/bin/env python3
"""QA-11 extra inputs (generated; writers from QA-10 gen_pack10.py, imported by path).
  q-swf-heavy-120/heavy.swf   FWS 1024x1024 px stage, 120 frames; 22 full-stage squares at 22 depths, one
                              moved per frame: every frame paints ~22 stage areas (slow-ish frames, < paint budget)
  q-zws-heavy-120/heavy.swf   the same tags behind a Metadata tag of 4-bit noise, ZWS (Python lzma preset 0),
                              declared length just under the 32 MiB cap (M1/M2: decode cost + frames)
  q-zws-py4bit-at-cap/f.swf   FE-8 M1 recipe (Python lzma, 4-bit noise, 2 frames) at the 32 MiB cap
  grid/                       60 1024x1024 RGB PNGs (grid thumbnails for the M2 starvation probe)
usage: gen11.py OUT_DIR"""
import sys, os, struct, zlib, lzma, random
out = sys.argv[1]
_argv = sys.argv; sys.argv = ["gen_pack10.py", "/tmp/qa11/throwaway/p", "/tmp/qa11/throwaway/o"]
ns = {"__name__": "gen_pack10"}
exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gen_pack10.py")).read(), ns)
sys.argv = _argv
tag, matrix, rect, square_shape = ns["tag"], ns["matrix"], ns["rect"], ns["square_shape"]
def w(rel, b):
    p = os.path.join(out, rel); os.makedirs(os.path.dirname(p), exist_ok=True); open(p, "wb").write(b); print(rel, len(b), flush=True)
CAP = 32 * 1024 * 1024
W = 1024; D = 22; F = 120
def heavy_tags(pad_tag=b""):
    t = tag(9, b"\xff\xff\xff") + pad_tag
    for c in range(D): t += square_shape(1 + c, ((c * 37) % 256, (c * 91) % 256, (c * 13) % 256), size_px=W)
    for d in range(1, D + 1): t += tag(26, bytes([0x06]) + struct.pack("<HH", d, d) + matrix(0, 0))
    for f in range(F):
        d = f % D + 1
        t += tag(26, bytes([0x05]) + struct.pack("<H", d) + matrix((f * 7) % 200 * 20, (f * 3) % 200 * 20)) + tag(1, b"")
    return t + tag(0, b"")
def fws_from(tags):
    hdr = rect(0, W * 20, 0, W * 20) + struct.pack("<HH", 12 << 8, F)
    return b"FWS" + bytes([10]) + struct.pack("<I", 8 + len(hdr) + len(tags)) + hdr + tags
def zws_of(fws, preset=0):
    comp = lzma.compress(fws[8:], format=lzma.FORMAT_ALONE, preset=preset)
    return b"ZWS" + bytes([13]) + fws[4:8] + struct.pack("<I", len(comp) - 13) + comp[:5] + comp[13:]
rnd = random.Random(11)
def noise(n): return bytes(b & 0x0F for b in rnd.randbytes(n))
w("q-swf-heavy-120/heavy.swf", fws_from(heavy_tags()))
base = len(fws_from(heavy_tags(tag(77, b"x" * 100))))  # long-form tag of 100 bytes: header 6
pad_n = CAP - 64 - (base - 100)
f = fws_from(heavy_tags(tag(77, noise(pad_n))))
assert struct.unpack("<I", f[4:8])[0] <= CAP, len(f)
w("q-zws-heavy-120/heavy.swf", zws_of(f))
# FE-8 M1 recipe at the cap: RECT(0,8000,0,8000) + rate 12 + 2 frames + tag 77 (long) + ShowFrame x2 + End
hdr = rect(0, 8000, 0, 8000) + struct.pack("<HH", 12 << 8, 2)
fixed = len(hdr) + 6 + 2 + 2 + 2
pl = CAP - 8 - fixed
body = hdr + struct.pack("<HI", (77 << 6) | 63, pl) + noise(pl) + tag(1, b"") * 2 + tag(0, b"")
fw = b"FWS" + bytes([10]) + struct.pack("<I", 8 + len(body)) + body
assert struct.unpack("<I", fw[4:8])[0] == CAP
w("q-zws-py4bit-at-cap/f.swf", zws_of(fw))
# grid pack
def png_rgb(wd, ht, seed):
    base_row = bytes((i * 7 + seed) % 256 for i in range(wd * 3 + 256))
    raw = b"".join(b"\x00" + base_row[y % 256: y % 256 + wd * 3] for y in range(ht))
    def ch(t, d): c = struct.pack(">I", len(d)) + t + d; return c + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", wd, ht, 8, 2, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw, 1)) + ch(b"IEND", b"")
for i in range(60): w(f"grid/g{i:02d}/tile{i:02d}.png", png_rgb(1024, 1024, i))
