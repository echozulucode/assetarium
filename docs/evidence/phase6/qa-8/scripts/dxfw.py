import sys, io, struct, urllib.request
from PIL import Image
B=sys.argv[1]; exec(open('/tmp/qa8/scripts/cards.py').read())
b=post("search",{"q":{"query":"plan","filters":{}}},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{c}I",b[16:]))
x=[x for x in post("get_cards",{"generation":g,"rows":rows})['cards'] if x['formats']==['dxf']][0]
for size in (256,1024,2048):
    im=Image.open(io.BytesIO(urllib.request.urlopen(f"{B}/thumb/{x['id']}/{size}").read())).convert('RGBA'); W,H=im.size; px=im.load()
    runs=[]
    for col in range(W//8, W, W//8):
        r=0
        for y in range(H):
            if px[col,y][3]>0: r+=1
            elif r: runs.append(r); r=0
    runs.sort(); print(size, im.size, "median stroke run", runs[len(runs)//2] if runs else None)
