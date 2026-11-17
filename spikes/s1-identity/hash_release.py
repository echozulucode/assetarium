#!/usr/bin/env python3
"""Hash every file under a release folder: one read feeds SHA-256 and BLAKE3.

Usage: hash_release.py ROOT OUT.ndjson [--ram-pack SUBDIR --ram-out FILE.json]

Output is NDJSON, one record per file, appended and resumable (paths already
present in OUT are skipped). Only paths, sizes, hashes and timings are written.
Per-file timing fields (nanoseconds): read_ns, sha_ns, b3_ns. Hashers run on
the calling thread, so process_time deltas equal CPU time per hasher.
"""
import hashlib, json, os, sys, time, unicodedata
from blake3 import blake3

CHUNK = 1 << 20


def walk(root):
    out = []
    for dp, dn, fn in os.walk(root):
        dn.sort()
        for f in sorted(fn):
            full = os.path.join(dp, f)
            out.append(os.path.relpath(full, root).replace(os.sep, "/"))
    return out


def hash_file(full):
    sha, b3 = hashlib.sha256(), blake3()
    read_ns = sha_ns = b3_ns = sha_cpu = b3_cpu = 0
    size = 0
    pc, pt = time.perf_counter_ns, time.process_time_ns
    with open(full, "rb", buffering=0) as fh:
        while True:
            t = pc(); buf = fh.read(CHUNK); read_ns += pc() - t
            if not buf:
                break
            size += len(buf)
            t = pc(); c = pt(); sha.update(buf); sha_cpu += pt() - c; sha_ns += pc() - t
            t = pc(); c = pt(); b3.update(buf); b3_cpu += pt() - c; b3_ns += pc() - t
    return dict(size=size, sha256=sha.hexdigest(), blake3=b3.hexdigest(),
                read_ns=read_ns, sha_ns=sha_ns, b3_ns=b3_ns,
                sha_cpu_ns=sha_cpu, b3_cpu_ns=b3_cpu)


def ram_rehash(root, sub, out):
    """Read all files of one pack into RAM, then time each hasher alone."""
    rels = [r for r in walk(root) if r.startswith(sub.rstrip("/") + "/")]
    t = time.perf_counter(); blobs = []
    for r in rels:
        with open(os.path.join(root, r), "rb") as fh:
            blobs.append(fh.read())
    read_s = time.perf_counter() - t
    total = sum(map(len, blobs))
    res = dict(pack=sub, files=len(rels), bytes=total, mount_read_s=read_s)
    for name, mk in (("sha256", hashlib.sha256), ("blake3", blake3)):
        best = None
        for _ in range(3):
            w = time.perf_counter(); c = time.process_time()
            for b in blobs:
                h = mk(); h.update(b); h.digest()
            w = time.perf_counter() - w; c = time.process_time() - c
            if best is None or w < best[0]:
                best = (w, c)
        res[name] = dict(wall_s=best[0], cpu_s=best[1], mb_per_s=total / 1e6 / best[0])
    json.dump(res, open(out, "w"), indent=1)
    print(json.dumps(res, indent=1))


def main():
    a = sys.argv[1:]
    if len(a) >= 4 and a[2] == "--ram-pack":
        ram_rehash(a[0], a[3], a[5]); return
    root, out = a[0], a[1]
    done = set()
    if os.path.exists(out):
        with open(out) as f:
            for line in f:
                try: done.add(json.loads(line)["path"])
                except Exception: pass  # truncated tail line
    rels = walk(root)
    print(f"files on disk: {len(rels)}, already done: {len(done)}", flush=True)
    t0 = time.time(); n = 0
    with open(out, "a") as o:
        for r in rels:
            if r in done: continue
            rec = hash_file(os.path.join(root, r)); rec["path"] = r
            o.write(json.dumps(rec) + "\n"); o.flush(); n += 1
            if n % 1000 == 0:
                o.flush(); print(f"{n} files, {time.time()-t0:.0f}s", flush=True)
    print(f"done: {n} new records in {time.time()-t0:.0f}s", flush=True)


if __name__ == "__main__":
    main()
