# QA-8: get_cards over dependency-format rows only (pack "deps", formats given), cold then warm.
import sys, time, json, statistics, collections
B=sys.argv[1]; label=sys.argv[2]; fmts=sys.argv[3].split(",") if len(sys.argv)>3 and sys.argv[3] else []
exec(open('/tmp/qa8/scripts/cards.py').read())
def pct(ts):
    ts=sorted(ts); return {"n":len(ts),"p50":round(statistics.median(ts),2),"p95":round(ts[max(0,int(len(ts)*0.95)-1)],2),"max":round(ts[-1],2)}
q={"query":"","filters":{"packs":["deps"],"formats":fmts}}
b=post("search",{"q":q},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{(len(b)-16)//4}I",b[16:]))
out={"label":label,"formats":fmts,"rows":c}
cold=[]; empty=0; kinds=collections.Counter()
for i in range(10):
    off=(i*7919*200+333) % (len(rows)-200); win=rows[off:off+200]
    t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":win}); cold.append((time.perf_counter()-t)*1000)
    empty+=sum(1 for x in r['cards'] if x.get('thumbKey') and not x.get('thumbVersion'))
out["cold_200_each"]=[round(x,1) for x in cold]
for n in (200,2000):
    ts=[]
    for i in range(23):
        off=(i*9973*n+17) % (len(rows)-n); win=rows[off:off+n]
        t=time.perf_counter(); r=post("get_cards",{"generation":g,"rows":win}); ts.append((time.perf_counter()-t)*1000)
        for x in r['cards']:
            kinds[(x.get('format') or x.get('kind') or '?', bool(x.get('thumbVersion')))]+=1
    out[f"warm_{n}"]=pct(ts[3:])
out["sample_card"]=r['cards'][0]
out["cards_with_key_but_empty_version_cold"]=empty
out["format_version_counts"]={f"{k[0]}|{'v' if k[1] else 'NOV'}":v for k,v in kinds.items()}
print(json.dumps(out))
