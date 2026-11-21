import sys, time, json, statistics
# WP-75 (QA-8 O2): the query field of SearchQuery is "query"; "text" was ignored, so every query was empty.
B=sys.argv[1]; label=sys.argv[2]
import os; exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cards.py')).read())  # WP-75: cards.py beside this script
c,g,rows=search({"query":""})
out={"label":label,"total":c}
for q in ({"query":""},):
    pass
for n in (200, 2000):
    ts=[]
    for i in range(25):
        off=(i*9973*n) % (len(rows)-n)
        win=rows[off:off+n]
        t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":win}); ts.append((time.perf_counter()-t)*1000)
        assert len(r['cards'])==n
    ts=ts[3:]; ts.sort()
    out[f"get_cards_{n}"]={"n":len(ts),"p50":round(statistics.median(ts),1),"p95":round(ts[int(len(ts)*0.95)-1] if len(ts)>1 else ts[0],1),"max":round(ts[-1],1),"emptyThumbVersion":sum(1 for x in r['cards'] if not x.get('thumbVersion'))}
# search and facet_counts with the default hidden exclusion, a few queries
for name,args in (("search",None),("facet_counts",None)):
    ts=[]
    for q in ("crate","door*","stone wall","-tree","re:^ch","",):
        for _ in range(4):
            t=time.perf_counter()
            if name=="search": search({"query":q})
            else: post("facet_counts",{"q":{"query":q}})
            ts.append((time.perf_counter()-t)*1000)
    ts.sort(); out[name]={"n":len(ts),"p50":round(statistics.median(ts),1),"p95":round(ts[int(len(ts)*0.95)-1],1),"max":round(ts[-1],1)}
print(json.dumps(out))
