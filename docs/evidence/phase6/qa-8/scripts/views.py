# QA-8: GET /thumb/<id>/<size> for every asset of the hostile catalog through the bridge; one line per request.
import sys, sqlite3, time, urllib.request, urllib.error
B=sys.argv[1]; packs=sys.argv[2].split(",")
ix=sqlite3.connect('file:/tmp/qa8/hcat/xdg/com.echozed.assetarium/index.sqlite3?mode=ro',uri=True)
for pack in packs:
    for (aid,) in ix.execute("select a.id from assets a join packs p on p.id=a.pack_id where p.slug=?",(pack,)):
        for size in (2048,1024,256):
            t=time.perf_counter()
            try:
                with urllib.request.urlopen(f"{B}/thumb/{aid}/{size}", timeout=150) as r:
                    b=r.read(); st=r.status; ct=r.headers.get('content-type'); cc=r.headers.get('cache-control'); prob=r.headers.get('x-assetarium-problem') or ''
            except urllib.error.HTTPError as e:
                b=e.read(); st=e.code; ct=e.headers.get('content-type'); cc=e.headers.get('cache-control'); prob=b[:40]
            except Exception as e:
                st='EXC'; b=b''; ct=str(e)[:60]; cc=''; prob=''
            print(f"{pack}\t{aid}\t{size}\t{st}\t{(time.perf_counter()-t)*1000:.0f}ms\t{len(b)}\t{ct}\t{cc}\t{prob}", flush=True)
