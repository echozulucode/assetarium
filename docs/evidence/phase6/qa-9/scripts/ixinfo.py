import sqlite3, sys
c = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
print("user_version", c.execute("pragma user_version").fetchone()[0])
for t in ("files", "assets", "representations", "file_refs", "handles", "regions"):
    print(t, c.execute(f"select count(*) from {t}").fetchone()[0])
want = {("representations", "file_id"), ("file_refs", "target_file_id"), ("handles", "asset_id"), ("regions", "parent_id")}
rows = c.execute("select name, tbl_name, sql from sqlite_master where type='index' and sql is not null").fetchall()
for tbl, col in sorted(want):
    hits = [n for n, t, s in rows if t == tbl and s and s.replace(" ", "").lower().endswith(f"({col})")]
    print("fk-index", f"{tbl}({col})", hits or "MISSING")
print("packs", c.execute("select slug, (select count(*) from files f where f.pack_id=p.id) from packs p").fetchall())
