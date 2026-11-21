import sys, io, json, struct, urllib.request
from PIL import Image
from collections import Counter
B=sys.argv[1]
def post(n,b,raw=False):
    rq=urllib.request.Request(f"{B}/api/{n}",data=json.dumps(b).encode(),method="POST",headers={"Origin":"http://localhost:1420","Content-Type":"application/json"})
    with urllib.request.urlopen(rq) as r: x=r.read()
    return x if raw else json.loads(x)
b=post("search",{"q":{"query":"","filters":{"packs":["dup"],"formats":["fbx"]}}},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{c}I",b[16:]))
for x in post("get_cards",{"generation":g,"rows":rows})["cards"]:
    with urllib.request.urlopen(f"{B}/thumb/{x['id']}/256?v={x['thumbVersion']}") as r: im=Image.open(io.BytesIO(r.read())).convert("RGBA")
    cnt=Counter(tuple(v//64*64 for v in p[:3]) for p in im.get_flattened_data() if p[3]>200)
    print(x['handle'][:60], x['thumbVersion'], cnt.most_common(1))
