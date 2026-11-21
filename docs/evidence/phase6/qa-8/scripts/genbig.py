import sys, random, zlib, struct
from pathlib import Path
out=Path(sys.argv[1]); n=int(sys.argv[2])
def png(r,g,b):
    raw=b"".join(b"\x00"+bytes([r,g,b,255])*4 for _ in range(4))
    def ch(t,d): c=struct.pack(">I",len(d))+t+d; return c+struct.pack(">I",zlib.crc32(t+d)&0xffffffff)
    return b"\x89PNG\r\n\x1a\n"+ch(b"IHDR",struct.pack(">IIBBBBB",4,4,8,6,0,0,0))+ch(b"IDAT",zlib.compress(raw))+ch(b"IEND",b"")
words="crate door tree stone wall banner chest barrel knight sword bush rock grass fence gate pillar torch tile hex road".split()
random.seed(7)
for i in range(n):
    d=out/f"set{i%40:02d}"/f"sub{(i//40)%25:02d}"; d.mkdir(parents=True,exist_ok=True)
    w=words[i%len(words)]
    (d/f"{w}_{i:06d}_{words[(i*7)%len(words)]}.png").write_bytes(png(i%256,(i//256)%256,(i*31)%256))
