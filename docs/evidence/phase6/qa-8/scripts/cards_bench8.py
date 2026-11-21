# QA-8: QA-7 cards_bench.py plus a cold phase (the first calls after the bridge starts).
import sys, time, json, statistics
# WP-75 (QA-8 O2): the query field of SearchQuery is "query"; "text" was ignored, so every query was empty.
B=sys.argv[1]; label=sys.argv[2]
import os; exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cards.py')).read())  # WP-75: cards.py beside this script
def pct(ts):
    ts=sorted(ts); return {"n":len(ts),"p50":round(statistics.median(ts),2),"p95":round(ts[max(0,int(len(ts)*0.95)-1)],2),"max":round(ts[-1],2)}
out={"label":label}
# cold: the very first calls, 200 rows from distinct windows, no warm-up
t=time.perf_counter(); c,g,rows=search({"query":""}); out["first_search_ms"]=round((time.perf_counter()-t)*1000,1)
out["total"]=c
cold=[]
for i in range(10):
    off=(i*7919*200+12345) % (len(rows)-200); win=rows[off:off+200]
    t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":win}); cold.append((time.perf_counter()-t)*1000)
    assert len(r['cards'])==200
out["cold_get_cards_200_each"]=[round(x,2) for x in cold]
out["cold_get_cards_200"]=pct(cold)
t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":rows[100000:102000]}); out["cold_get_cards_2000_first"]=round((time.perf_counter()-t)*1000,1)
for n in (200, 2000):
    ts=[]
    for i in range(25):
        off=(i*9973*n) % (len(rows)-n)
        win=rows[off:off+n]
        t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":win}); ts.append((time.perf_counter()-t)*1000)
        assert len(r['cards'])==n
    ts=ts[3:]
    d=pct(ts); d["emptyThumbVersion"]=sum(1 for x in r['cards'] if not x.get('thumbVersion')); out[f"get_cards_{n}"]=d
for name in ("search","facet_counts"):
    ts=[]
    for q in ("crate","door*","stone wall","-tree","re:^ch","",):
        for _ in range(4):
            t=time.perf_counter()
            if name=="search": search({"query":q})
            else: post("facet_counts",{"q":{"query":q}})
            ts.append((time.perf_counter()-t)*1000)
    out[name]=pct(ts)
print(json.dumps(out))
