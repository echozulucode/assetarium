import sys, json, struct, urllib.request
B=sys.argv[1]
def post(n,b,raw=False):
    rq=urllib.request.Request(f"{B}/api/{n}",data=json.dumps(b).encode(),method="POST",headers={"Origin":"http://localhost:1420","Content-Type":"application/json"})
    with urllib.request.urlopen(rq) as r: x=r.read()
    return x if raw else json.loads(x)
b=post("search",{"q":{"query":"","filters":{"packs":["qa10"]}}},raw=True); c=struct.unpack("<I",b[4:8])[0]
fc=post("facet_counts",{"q":{"query":"","filters":{"packs":["qa10"]}}})
print(sys.argv[2], "search count", c, "hiddenFormats", fc["hiddenFormats"], "hiddenExcluded", fc["hiddenExcluded"])
