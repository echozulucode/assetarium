#!/usr/bin/env python3
"""WP-S5 step 1: extract path/size/format/category/pack from asset-index pack YAMLs.

usage: extract_corpus.py <asset-index-dir> <out.tsv.gz> [--resume]

Line-based (no YAML parse) for speed; the `asset_count` of each pack file is
checked against the number of records seen. Output columns (TSV, header row):
collection, pack, relative_path, size_bytes, format, category.
Only metadata is read; no asset bytes are touched.
Chunking: per-pack-file shards go to <out>.parts/ so a run killed at the tool
time limit can be resumed with --resume.
"""
import gzip, os, sys, glob, re, json

def unq(v):
    v = v.strip()
    if len(v) >= 2 and v[0] == "'" and v[-1] == "'":
        return v[1:-1].replace("''", "'")
    if len(v) >= 2 and v[0] == '"' and v[-1] == '"':
        if '\\' not in v:
            return v[1:-1]
        import yaml  # rare: escapes in double-quoted scalars
        return yaml.safe_load(v)
    return v

def parse(path):
    expect = None
    recs = []
    cur = None
    bad = 0
    with open(path, encoding='utf-8') as f:
        for line in f:
            if line.startswith('asset_count:'):
                expect = int(line.split(':', 1)[1])
            elif line.startswith('- id:'):
                cur = {}
                recs.append(cur)
            elif cur is not None and line.startswith('  ') and not line.startswith('   '):
                k, _, v = line[2:].partition(':')
                if k in ('pack', 'category', 'format', 'size_bytes', 'relative_path'):
                    vs = v.strip()
                    if k == 'relative_path' and (not vs or (vs[0] in '\'"' and (len(vs) < 2 or vs[-1] != vs[0]))):
                        bad += 1  # multi-line scalar: refuse rather than mis-parse
                    cur[k] = unq(v)
    return expect, recs, bad

def main():
    idx, out = sys.argv[1], sys.argv[2]
    resume = '--resume' in sys.argv
    parts = out + '.parts'
    os.makedirs(parts, exist_ok=True)
    totals = {}
    files = sorted(glob.glob(os.path.join(idx, 'assets', '*', 'packs', '*.yaml')))
    for p in files:
        coll = p.split(os.sep)[-3]
        shard = os.path.join(parts, coll + '__' + os.path.basename(p) + '.tsv')
        if resume and os.path.exists(shard):
            continue
        expect, recs, bad = parse(p)
        if expect != len(recs) or bad:
            sys.exit(f'MISMATCH {p}: asset_count={expect} records={len(recs)} continuation_lines={bad}')
        with open(shard + '.tmp', 'w', encoding='utf-8', newline='\n') as o:
            for r in recs:
                rp = r['relative_path']
                if '\t' in rp or '\n' in rp:
                    sys.exit('tab/newline in path ' + p)
                o.write('\t'.join([coll, r.get('pack', ''), rp, r['size_bytes'],
                                   r.get('format', ''), r.get('category', '')]) + '\n')
        os.replace(shard + '.tmp', shard)
    n = 0
    with gzip.open(out, 'wt', encoding='utf-8', newline='\n', compresslevel=6) as o:
        o.write('collection\tpack\trelative_path\tsize_bytes\tformat\tcategory\n')
        for s in sorted(glob.glob(os.path.join(parts, '*.tsv'))):
            with open(s, encoding='utf-8') as f:
                for line in f:
                    o.write(line)
                    n += 1
                    c = line.split('\t', 1)[0]
                    totals[c] = totals.get(c, 0) + 1
    print(json.dumps({'total': n, 'per_collection': totals}, indent=1))
    if n != 243885:
        sys.exit(f'STOP: extracted {n} != 243885')

if __name__ == '__main__':
    main()
