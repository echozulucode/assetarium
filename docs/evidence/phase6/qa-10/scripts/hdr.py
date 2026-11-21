import sys, urllib.request, urllib.error, sqlite3, time, io
from PIL import Image
B=sys.argv[1]; cat=sys.argv[2]; size=sys.argv[3]
aid=sqlite3.connect(f"file:{cat}/xdg/com.echozed.assetarium/index.sqlite3?mode=ro",uri=True).execute("select asset_id from files where asset_id is not null order by size desc limit 1").fetchone()[0]
t=time.perf_counter()
try:
    r=urllib.request.urlopen(f"{B}/thumb/{aid}/{size}",timeout=300); b=r.read(); h=dict(r.headers); st=r.status
except urllib.error.HTTPError as e: b=e.read(); h=dict(e.headers); st=e.code
im=Image.open(io.BytesIO(b)); print(st, round(time.perf_counter()-t,2), {k:v for k,v in h.items() if k.lower().startswith(('x-','cache','content-type'))}, im.size)
im.convert('RGB').resize((256, int(256*im.size[1]/im.size[0]))).save(f'/tmp/qa10/hdr-{size}.png')
