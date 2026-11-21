import sys, time, struct
B=sys.argv[1]; exec(open('/tmp/qa8/scripts/cards.py').read())
q={"query":"","filters":{"packs":["deps"],"formats":[sys.argv[2]]}}
b=post("search",{"q":q},raw=True); c,g=struct.unpack("<Iq",b[4:16]); rows=list(struct.unpack(f"<{(len(b)-16)//4}I",b[16:]))
for i in range(6):
    t=time.perf_counter(); post("get_cards",{"generation":g,"rows":rows[i*200:(i+1)*200]}); print(round((time.perf_counter()-t)*1000), flush=True)
