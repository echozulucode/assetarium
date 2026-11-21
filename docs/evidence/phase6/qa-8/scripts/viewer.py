import sys, json, sqlite3
B=sys.argv[1]; exec(open('/tmp/qa8/scripts/cards.py').read())
ix=sqlite3.connect('file:/tmp/qa8/hcat/xdg/com.echozed.assetarium/index.sqlite3?mode=ro',uri=True)
for pack in sys.argv[2].split(","):
    aid=ix.execute("select a.id from assets a join packs p on p.id=a.pack_id where p.slug=?",(pack,)).fetchone()[0]
    v=post("get_asset_view",{"id":aid}); vw=v.get('viewer') or {}
    print(pack, json.dumps({k:vw.get(k) for k in ('kind','format','problem','note','main')})[:300])
