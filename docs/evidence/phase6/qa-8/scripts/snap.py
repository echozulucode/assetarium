import hashlib, os, sqlite3, sys, json
cat, idx, out = sys.argv[1], sys.argv[2], sys.argv[3]
s = {}
for root, _, files in os.walk(cat):
    for f in files:
        p = os.path.join(root, f)
        if f.startswith('.assetarium.lock'): continue
        s[os.path.relpath(p, cat)] = hashlib.sha256(open(p, 'rb').read()).hexdigest()
c = sqlite3.connect(f"file:{idx}?mode=ro", uri=True)
cols = [r[1] for r in c.execute("pragma table_info(assets)")]
want = [x for x in ("id", "handle", "media", "kind", "rig") if x in cols]
rows = sorted(c.execute(f"select {','.join(want)} from assets").fetchall())
json.dump({"files": s, "assets_cols": want, "assets": rows}, open(out, "w"), indent=0)
print(len(s), "catalog files;", len(rows), "index rows; cols", want)
