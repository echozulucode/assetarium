import subprocess,json,sys,base64
p=subprocess.Popen([sys.argv[1],"mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
n=[0]
def rpc(m,params=None,notif=False):
    msg={"jsonrpc":"2.0","method":m}
    if params is not None: msg["params"]=params
    if not notif: n[0]+=1; msg["id"]=n[0]
    p.stdin.write(json.dumps(msg)+"\n"); p.stdin.flush()
    if notif: return None
    while True:
        l=json.loads(p.stdout.readline())
        if l.get("id")==n[0]: return l
r=rpc("initialize",{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"qa4","version":"0"}})
print("server",r["result"]["serverInfo"]); rpc("notifications/initialized",{},True)
t=rpc("tools/list")["result"]["tools"]; print("tools",[x["name"] for x in t])
ids=open(sys.argv[2]).read().split()
r=rpc("tools/call",{"name":"preview_assets","arguments":{"ids":ids[:48]}})
res=r.get("result") or r
print("error?",res.get("isError"),r.get("error"))
tot=0
for c in res["content"]:
    if c["type"]=="image": b=base64.b64decode(c["data"]); tot+=len(b); open("/tmp/qa4/mcp_sheet.png","wb").write(b); print("image",c["mimeType"],len(b))
    elif c["type"]=="text": print("text",c["text"][:300].replace("\n"," | "), len(c["text"]))
    else: print(c["type"])
print("structured keys", list((res.get("structuredContent") or {}).keys()))
rs=rpc("resources/templates/list"); print("templates",json.dumps(rs.get("result",rs))[:300])
for u in (sys.argv[3:] or []):
    r=rpc("resources/read",{"uri":u}); x=r.get("result",r)
    if "contents" in x:
        for c in x["contents"]: print("resource",u,c.get("mimeType"),len(c.get("blob") or c.get("text") or ""))
    else: print("resource err",u,json.dumps(x)[:200])
p.stdin.close()
