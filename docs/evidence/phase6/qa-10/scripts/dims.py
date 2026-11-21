import sys, urllib.request, io, sqlite3
from PIL import Image
B=sys.argv[1]; cat=sys.argv[2]; pack=sys.argv[3]; sizes=sys.argv[4].split(',')
ix=sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro",uri=True)
for (aid,h) in ix.execute("select a.id, a.handle from assets a join packs p on p.id=a.pack_id where p.slug=?",(pack,)):
    for s in sizes:
        try:
            with urllib.request.urlopen(f"{B}/thumb/{aid}/{s}") as r: b=r.read(); print(h, s, r.status, Image.open(io.BytesIO(b)).size, len(b))
        except Exception as e: print(h, s, e)
