# QA-8 check 6/7 through the bridge: pack protocol table, views, D2 (OBJ 8.3 vs direct), D3 (MAT version), viewer kinds.
import sys, json, struct, hashlib, urllib.request, urllib.error, sqlite3
B=sys.argv[1]; exec(open('/tmp/qa8/scripts/cards.py').read())
def get(path, origin=True):
    rq=urllib.request.Request(B+path, headers={"Origin":"http://localhost:1420"} if origin else {})
    try:
        with urllib.request.urlopen(rq, timeout=60) as r: return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e: return e.code, dict(e.headers), e.read()
print("## pack protocol")
for p in ["/qa/Vector/red%20square.svg","/qa/Vector/external.svg","/qa/Flash/sprites.swf","/qa/Materials/Red.mat","/qa/Maps/level.tmx","/qa/Maps/tiles.tsx","/qa/Drawings/plan.dxf","/qa/Mesh/cube_bin.stl","/qa/Mesh/cube%20ascii.stl","/qa/Models3ds/crate1.3ds","/qa/Models3ds/barrel_diffuse.png","/qa/Models3ds/BARREL~1.PNG","/qa/Data/atlas.xml","/qa/Docs/site.url","/qa/Data/loose.meta","/qa/Textures/white.png.meta","/qa/Maps/..%2f..%2f..%2foutside%2fevil.png","/qa/../outside/evil.png","/qa/License.txt","/qa/ModelsObj/box.mtl","/qa/ModelsObj/wood%20texture.png","/qa/ModelsObj/WOODTE~1.PNG"]:
    st,h,b=get("/pack"+p); print(st, h.get('content-type'), len(b), p)
b=post("search",{"q":{"query":"","filters":{}}},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{c}I",b[16:]))
cards=post("get_cards",{"generation":g,"rows":rows})['cards']
by={x['handle']:x for x in cards}
print("## cards", c, "hiddenFormats default; empty thumbVersion:", [x['handle'] for x in cards if not x['thumbVersion']])
print("## views and thumbs")
for x in cards:
    view=post("get_asset_view",{"id":x['id']}); v=view.get('viewer') or {}
    line=[x['handle'], x['kind'], ','.join(x['formats']), 'v='+x['thumbVersion'], 'viewer='+str(v.get('kind')), 'fmt='+str(v.get('format'))]
    for size in (256,1024,2048):
        st,h,bb=get(f"/thumb/{x['id']}/{size}?v={x['thumbVersion']}", origin=False)
        line.append(f"{size}:{st}:{(h.get('cache-control') or '')[:9]}:{hashlib.sha256(bb).hexdigest()[:8]}")
    if v.get('kind')=='raster': line.append('viewVersion='+str((v.get('view') or {}).get('version')))
    print('  '.join(line))
