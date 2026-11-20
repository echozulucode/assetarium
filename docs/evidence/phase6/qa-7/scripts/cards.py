import json, struct, sys, urllib.request, time
B = sys.argv[1]
def post(name, body, raw=False):
    rq = urllib.request.Request(f"{B}/api/{name}", data=json.dumps(body).encode(), method="POST",
        headers={"Origin": "http://localhost:1420", "Content-Type": "application/json"})
    with urllib.request.urlopen(rq) as r:
        b = r.read()
    return b if raw else json.loads(b)
def search(q):
    b = post("search", {"q": q}, raw=True)
    assert b[:4] == b"ASR1", b[:8]
    count, gen = struct.unpack("<Iq", b[4:16])
    rows = list(struct.unpack(f"<{(len(b)-16)//4}I", b[16:]))
    return count, gen, rows
