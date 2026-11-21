# QA-8 check 5 (FE-7 M2): ERR placeholders while a file fails, and the same URL after the fix.
import sys, json, os, time, struct, urllib.request, urllib.error, hashlib
B=sys.argv[1]; SRC='/tmp/qa8/m2/src/m2'
exec(open('/tmp/qa8/scripts/cards.py').read())
def get(path):
    try:
        with urllib.request.urlopen(B+path, timeout=60) as r: return r.status, dict(r.headers), r.read()
    except urllib.error.HTTPError as e: return e.code, dict(e.headers), e.read()
def cards():
    b=post("search",{"q":{"query":"","filters":{}}},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{(len(b)-16)//4}I",b[16:]))
    return {x['name']+'.'+x['formats'][0]:x for x in post("get_cards",{"generation":g,"rows":rows})['cards']}
def show(tag, name, aid, size, v):
    st,h,b=get(f"/thumb/{aid}/{size}?v={v}")
    cc=h.get('Cache-Control') or h.get('cache-control'); et=h.get('ETag') or h.get('etag')
    print(f"{tag:<28} {name:<14} {size:>4} v={v:<12} {st} cc={cc!s:<30} etag={et} problem={h.get('X-Assetarium-Problem') or h.get('x-assetarium-problem')} sha={hashlib.sha256(b).hexdigest()[:10]} {len(b)}B")
    return cc
C=cards(); print({k:(v['id'],v['thumbVersion']) for k,v in C.items()})
targets=[('plain.png',256),('level.tmx',256),('level.tmx',2048),('overdraw.swf',256),('overdraw.swf',2048)]
bad=[]
step=sys.argv[2]
for name,size in targets:
    x=C[name]; cc=show(step,name,x['id'],size,x['thumbVersion'])
    print("   ", "IMMUTABLE" if cc and 'immutable' in cc else "")
