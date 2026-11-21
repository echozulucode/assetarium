#!/usr/bin/env python3
"""Minimal MCP stdio client for QA-7. Usage: mcp_client.py BIN SCRIPT.json [extra server args...]
SCRIPT is a JSON list of [method, params] pairs sent after initialize; prints each response."""
import json, subprocess, sys

binp, script = sys.argv[1], json.load(open(sys.argv[2]))
p = subprocess.Popen([binp, "mcp", *sys.argv[3:]], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                     stderr=subprocess.PIPE, text=True, bufsize=1)
nid = 0
def call(method, params=None, notify=False):
    global nid
    msg = {"jsonrpc": "2.0", "method": method}
    if params is not None: msg["params"] = params
    if not notify:
        nid += 1; msg["id"] = nid
    p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()
    if notify: return None
    while True:
        line = p.stdout.readline()
        if not line: raise SystemExit("server closed: " + p.stderr.read())
        r = json.loads(line)
        if r.get("id") == nid: return r

init = call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "qa", "version": "0"}})
call("notifications/initialized", None, notify=True)
out = [{"method": "initialize", "result": init}]
for m, prm in script:
    out.append({"method": m, "params": prm, "response": call(m, prm)})
p.stdin.close(); p.wait(timeout=10)
print(json.dumps(out, indent=1))
