import sys, struct, urllib.request
B=sys.argv[1]; exec(open('/tmp/qa8/scripts/cards.py').read())
b=post("search",{"q":{"query":"","filters":{}}},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{c}I",b[16:]))
cards=post("get_cards",{"generation":g,"rows":rows})['cards']
for x in cards:
    if x['kind'] in ('material','tilemap','tileset') or x['formats']==['3ds'] or x['formats']==['obj']:
        with urllib.request.urlopen(f"{B}/thumb/{x['id']}/256?v={x['thumbVersion']}") as r: et=r.headers.get('etag'); cc=r.headers.get('cache-control')
        print(f"{x['handle']:<28} card thumbVersion={x['thumbVersion']!r:<16} served etag={et} cc={cc}")
