#!/usr/bin/env python3
"""Spike S4: how much do rules alone classify? (tiers 0-2 of plan section 5).

No model calls, no network. Reads the inventories named in work-package.md
(OKF logical-assets.ndjson, asset-index pack YAMLs) and, for Kenney .glb and
the 5-pack count check, a bounded amount of the asset tree (read only).

  classify_rules.py --pack kaykit|kenney|limezu --assets-root DIR [--out out]
  classify_rules.py --pack kenney --check-counts --assets-root DIR
"""
import argparse, collections, csv, glob, hashlib, json, math, os, re, struct
import subprocess, sys, time
import yaml

HERE = os.path.dirname(os.path.abspath(__file__))
KENNEY_DIR = "Kenney Game Assets All-in-1 3.5.0"
OKF_REL = "The Complete KayKit Collection v5/okf-kaykit-assets"
INDEX_REL = "asset-index"
THRESHOLDS = (0.9, 0.7)


def load_yaml(path):
    loader = getattr(yaml, "CSafeLoader", yaml.SafeLoader)
    with open(path, encoding="utf-8") as fh:
        return yaml.load(fh, Loader=loader)


def sha1(s):
    return hashlib.sha1(s.encode("utf-8")).hexdigest()


# --------------------------------------------------------------------------- rules
class Rules:
    def __init__(self, publisher, rules_dir):
        self.stop_cfg = load_yaml(os.path.join(rules_dir, "stop.yaml"))
        self.common = load_yaml(os.path.join(rules_dir, "common.yaml"))
        self.pub = load_yaml(os.path.join(rules_dir, publisher + ".yaml"))
        self.tax = load_yaml(os.path.join(HERE, "taxonomy.draft.yaml"))
        self.stop = set(self.stop_cfg["stop"])
        self.stop_re = [re.compile(r) for r in self.stop_cfg["stop_regex"]]
        self.variant_words = set(self.stop_cfg["variant_words"])
        self.colours = set(self.stop_cfg["colours"])
        self.colour_alias = self.stop_cfg["colour_aliases"]
        self.allowed = {c: set(k) for c, k in self.tax["categories"].items()}
        self.kind_only = set(self.tax["kind_only"])
        self.dicts = {}
        for dom in ("visual", "audio"):
            cats = self.common[dom]
            m = {}
            for cat, toks in cats.items():
                assert cat in self.allowed, cat
                for t in toks:
                    assert t not in m, (dom, t)
                    m[t] = cat
            self.dicts[dom] = m

    def dictionary(self, domain, overrides=None):
        m = dict(self.dicts[domain])
        if overrides:
            m.update(overrides)
        return m


    def category(self, kind, content, domain, overrides, roles, pack, folders):
        """Tier-2 category decision. Order: pack/folder force (0.7), head-last
        (props), head-first, phrases, whole-token dictionary (ground context and
        per-kind overlays), then role resolution."""
        pub, cm = self.pub, self.common
        low = [f.lower() for f in folders]
        pf = first_regex(pub.get("pack_force", {}), pack)
        if pf:
            return pf, 0.7, "force:pack"
        for f in low:
            ff = pub.get("folder_force", {}).get(f)
            if ff:
                return ff, 0.7, "force:folder:" + f
        if content and content[-1] in cm.get("head_last", {}):
            return cm["head_last"][content[-1]], 0.9, "headlast:" + content[-1]
        if content:
            hf = dict(cm.get("head_first", {}))
            for pat, tab in pub.get("head_first_pack", {}).items():
                if re.search(pat, pack):
                    hf.update(tab)
            if content[0] in hf:
                return hf[content[0]], 0.9, "headfirst:" + content[0]
        d = self.dictionary(domain, overrides)
        d.update(cm.get("by_kind", {}).get(kind, {}))
        ground = kind == "tile" or any(f in pub.get("ground_folders", []) for f in low) or \
            bool(re.search(pub.get("ground_packs", "^$"), pack))
        if ground:
            d.update({t: "terrain" for t in cm.get("ground_tokens", [])})
        hits, i = [], 0
        phr = cm.get("phrases", {})
        while i < len(content):
            if i + 1 < len(content) and (content[i] + " " + content[i + 1]) in phr:
                hits.append((content[i] + "_" + content[i + 1], phr[content[i] + " " + content[i + 1]]))
                i += 2
                continue
            if content[i] in d:
                hits.append((content[i], d[content[i]]))
            i += 1
        mixed = set(pub.get("mixed_folders", []))
        return resolve(hits, roles, mixed)

    def tokenize(self, name):
        """Return (content, colours, variants). Stop tokens vanish."""
        s = re.sub(r"([a-z])([A-Z])", r"\1_\2", name)
        s = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", s)
        raw = []
        for t in re.split(r"[^A-Za-z0-9]+", s):
            if not t:
                continue
            t = t.lower()
            if re.fullmatch(r"\d+(x\d+)+", t) or re.fullmatch(r"color\d+", t):
                raw.append(t)
                continue
            m = re.fullmatch(r"([a-z]{3,})(\d+)", t)
            if m:
                raw += [m.group(1), m.group(2)]
                continue
            m = re.fullmatch(r"(\d+)([a-z]{3,})", t)
            if m:
                raw += [m.group(1), m.group(2)]
                continue
            raw.append(t)
        content, colours, variants = [], [], []
        for t in raw:
            if t in self.stop or any(r.match(t) for r in self.stop_re):
                continue
            t = self.colour_alias.get(t, t)
            if t in self.colours or re.fullmatch(r"color\d+", t):
                colours.append(t)
            elif t.isdigit() or len(t) == 1 or t in self.variant_words or re.fullmatch(r"\d+(x\d+)+", t):
                variants.append(t)
            else:
                content.append(t)
        return content, colours, variants


def resolve(dict_hits, roles, mixed=()):
    """Resolve one field. dict_hits: [(token, value)], roles: [(value, source)].
    Returns (value, confidence, rule_id) or (None, 0, '').
    Confidence: 1.0 fact is handled by callers; 0.9 exact whole-token dictionary
    hit with one value, or two independent role sources agreeing; 0.7 a single
    role source; 0.5 conflict / weak."""
    vals = {v for _, v in dict_hits}
    if len(vals) == 1:
        toks = ",".join(sorted({t for t, _ in dict_hits}))
        return next(iter(vals)), 0.9, "dict:" + toks
    if len(vals) > 1:
        t, v = dict_hits[0]
        return v, 0.5, "conflict:" + ",".join(sorted(vals))
    if roles:
        rv = {v for v, _ in roles}
        if len(rv) == 1:
            # a role folder with mixed contents never corroborates and never exceeds 0.7
            srcs = sorted({s.split(":")[0] for _, s in roles if s.split(":", 1)[-1] not in mixed})
            conf = 0.9 if len(srcs) >= 2 else 0.7
            return next(iter(rv)), conf, "role:" + "+".join(sorted({s for _, s in roles}))
        # disagreement between role sources: most specific (first listed) at 0.5
        return roles[0][0], 0.5, "roleconflict:" + ",".join(sorted(rv))
    return None, 0.0, ""


def first_regex(table, text):
    for pat, val in table.items():
        if re.search(pat, text):
            return val
    return None


class Unit:
    __slots__ = ("pack", "key", "family", "kind", "kind_conf", "kind_rule", "cat", "cat_conf",
                 "cat_rule", "facets", "content", "extra")

    def __init__(self, pack, key):
        self.pack, self.key = pack, key
        self.family = key
        self.kind = self.cat = None
        self.kind_conf = self.cat_conf = 0.0
        self.kind_rule = self.cat_rule = ""
        self.facets = {}
        self.content = []
        self.extra = {}

    def conf(self):
        return min(self.kind_conf, self.cat_conf)


def finish_unit(rules, u):
    """Mark category/kind mismatches as weak."""
    if u.kind in rules.kind_only:
        u.extra["kind_only"] = True
        return
    if u.cat and u.kind and u.kind not in rules.allowed.get(u.cat, ()):
        u.cat_conf = min(u.cat_conf, 0.5)
        u.cat_rule += "|kind-mismatch"


# --------------------------------------------------------------------------- KayKit
def kaykit_short_pack(pack):
    p = re.sub(r"^KayKit ", "", pack)
    m = re.match(r"Mystery Monthly Series (\d+)", p)
    if m:
        return "MM" + m.group(1)
    return re.sub(r"\s+\(?[\d.]+\)?$", "", p)


def run_kaykit(args, rules):
    okf = os.path.join(args.assets_root, OKF_REL)
    sha = subprocess.run(["git", "-C", okf, "rev-parse", "HEAD"], capture_output=True, text=True,
                         env=dict(os.environ, GIT_OPTIONAL_LOCKS="0")).stdout.strip()
    rows = [json.loads(l) for l in open(os.path.join(okf, "analysis/models/logical-assets.ndjson"), encoding="utf-8")]
    pub = rules.pub
    colour_folders = set(pub["colour_folders"])
    dropped = set(pub["role_folders_dropped"])
    base_dict = {}
    units, oracle = [], []
    seen_keys = collections.Counter()
    for r in rows:
        parts = r["logical_key"].split("/")
        pack, rest = parts[0], parts[1:]
        folders, name = rest[:-1], r["name"]
        short = kaykit_short_pack(pack)
        shown = []
        for i, f in enumerate(folders):
            if f.lower() in dropped:
                continue
            f2 = re.sub(r"^\d+ - \w+ \d{4} - ", "", f)
            shown.append(f2)
        key = "/".join([short] + shown + [name])
        seen_keys[key] += 1
        if seen_keys[key] > 1:
            key += "#" + sha1(r["logical_key"])[:4]
        u = Unit(pack, key)
        # tier 0 facts from the OKF glTF metadata
        g = None
        exts = set()
        for v in r["variants"]:
            exts.add(v["extension"])
            if g is None and v["metadata"].get("gltf"):
                g = v["metadata"]["gltf"]
        meshes = skins = anims = None
        if g:
            meshes, skins, anims = g["mesh_count"], g["skin_count"], g["animation_count"]
            if anims:
                u.kind, u.kind_conf, u.kind_rule = "animation", 1.0, "fact:gltf-animations"
            else:
                u.kind, u.kind_conf, u.kind_rule = "model", 1.0, "fact:gltf-mesh"
        else:
            u.kind, u.kind_conf, u.kind_rule = "model", 0.9, "ext:" + ",".join(sorted(exts))
        content, colours, variants = rules.tokenize(name)
        fcolours = [f.lower() for f in folders if f.lower() in colour_folders]
        pack_ovr = first_regex(pub["dictionary_overrides"], pack)
        roles = []
        for f in folders:
            c = pub["folder_roles"].get(f.lower())
            if c:
                roles = [(c, "folder:" + f.lower())] + [x for x in roles if not x[1].startswith("folder:")]
        pr = first_regex(pub["pack_roles"], pack)
        if pr:
            roles.append((pr, "pack"))
        if roles and roles[0][0] == "character" and skins and u.kind == "model":
            roles.append(("character", "fact:skin"))
        if u.kind == "animation" and roles and roles[0][0] == "character":
            roles.append(("character", "fact:anim"))
        u.cat, u.cat_conf, u.cat_rule = rules.category(u.kind, content, "visual", pack_ovr, roles, pack, folders)
        finish_unit(rules, u)
        u.content = content
        facets = {"style": "low-poly", "perspective": "3d"}
        th = first_regex(pub["pack_theme"], pack)
        if th:
            facets["theme"] = th
        if colours or fcolours:
            facets["colour"] = (colours + fcolours)[0]
        if skins:
            facets["rigged"] = True
        if anims:
            facets["animated"] = True
        if variants:
            facets["variant"] = "_".join(variants)
        u.facets = facets
        u.family = "/".join([short] + [f for f in shown if f.lower() not in colour_folders and not re.fullmatch(r"color\d+", f.lower())] + ["_".join(content) or name.lower()])
        u.extra = {"okf_category": r["category"], "rigged": bool(skins), "animations": anims,
                   "meshes": meshes, "formats": sorted(r["formats"]), "variants_n": r["variant_count"]}
        units.append(u)
    # kind oracle (full)
    mism = []
    for u in units:
        oc = u.extra["okf_category"]
        if oc == "characters":
            ok = u.kind == "model" and u.extra["rigged"]
        elif oc == "animations":
            ok = u.kind == "animation"
        else:
            ok = u.kind == "model" and not u.extra["rigged"]
        if not ok:
            mism.append((oc, u.key, u.kind, u.extra["rigged"]))
    oc_counts = collections.Counter(u.extra["okf_category"] for u in units)
    info = {"okf_head": sha, "okf_records": len(rows), "okf_category_counts": dict(oc_counts),
            "oracle_mismatches": len(mism), "oracle_mismatch_list": [list(m) for m in mism[:40]],
            "oracle_by_class": dict(collections.Counter(m[0] for m in mism)),
            "fbx_only_units": sum(1 for u in units if u.kind_rule.startswith("ext:"))}
    return units, info


# --------------------------------------------------------------------------- Kenney
def read_glb_facts(path):
    with open(path, "rb") as fh:
        head = fh.read(20)
        if len(head) < 20 or head[:4] != b"glTF":
            return None
        clen, ctype = struct.unpack("<II", head[12:20])
        if ctype != 0x4E4F534A:
            return None
        j = json.loads(fh.read(clen).decode("utf-8", "replace"))
    return {"skins": len(j.get("skins", [])), "animations": len(j.get("animations", [])),
            "meshes": len(j.get("meshes", []))}


def kenney_paths(assets_root):
    pdir = os.path.join(assets_root, INDEX_REL, "assets/kenney-all-in-one-3.5.0/packs")
    out, yamls = [], []
    for f in sorted(glob.glob(os.path.join(pdir, "*.yaml"))):
        d = load_yaml(f)
        yamls.append((os.path.basename(f), d["asset_count"], len(d["assets"]),
                      [a["relative_path"] for a in d["assets"]]))
        for a in d["assets"]:
            im = a.get("image") or {}
            out.append((a["relative_path"], a.get("format"), im.get("width"), im.get("height")))
    return out, yamls


def check_counts(args):
    _, yamls = kenney_paths(args.assets_root)
    cand = []
    for fn, cnt, n, rels in yamls:
        dirs = collections.Counter("/".join(r.split("/")[:2]) for r in rels if r.count("/") >= 2)
        if len(dirs) == 1 and 20 <= cnt <= 300:
            cand.append((sha1(fn), fn, cnt, next(iter(dirs))))
    cand.sort()
    res = []
    for _, fn, cnt, d in cand[:5]:
        p = os.path.join(args.assets_root, KENNEY_DIR, d)
        found = int(subprocess.run("find %s -type f | wc -l" % json.dumps(p), shell=True,
                                   capture_output=True, text=True).stdout.strip() or -1)
        res.append({"yaml": fn, "dir": d, "asset_count": cnt, "find": found, "diff_pct": round(100.0 * abs(found - cnt) / max(cnt, 1), 3)})
    os.makedirs(args.out, exist_ok=True)
    json.dump({"count_check": res, "total_yaml_paths": sum(y[2] for y in yamls),
               "total_yaml_asset_count": sum(y[1] for y in yamls)},
              open(os.path.join(args.out, "kenney.countcheck.json"), "w"), indent=1)
    print(json.dumps(res, indent=1))


def run_kenney(args, rules):
    pub = rules.pub
    paths, yamls = kenney_paths(args.assets_root)
    collapse = [re.compile(p, re.I) for p in pub["collapse_folders"]]
    style_re = re.compile("|".join(pub["style_folders"]), re.I)
    colour_f = set(pub["colour_folders"])
    kind_roles = pub["kind_folder_roles"]
    unit_ext = {e: k for k, es in pub["unit_exts"].items() for e in es}
    excl = collections.Counter()
    groups = {}
    orphan = collections.Counter()
    strict = set()
    for rel, fmt, w, h in paths:
        parts = rel.split("/")
        if len(parts) < 3:
            excl["root-file"] += 1
            continue
        group, pack, folders, fname = parts[0], parts[1], parts[2:-1], parts[-1]
        stem, ext = os.path.splitext(fname)
        ext = ext.lower().lstrip(".")
        if group in pub["excluded_groups"]:
            excl["group:" + group] += 1
            continue
        if stem.lower() in pub["excluded_names"] or ext in pub["excluded_exts"]:
            excl["doc/license/preview-name"] += 1
            continue
        is_prev = any(re.fullmatch(r"previews?", f, re.I) for f in folders)
        kept, colour, style = [], None, None
        for f in folders:
            fl = f.lower()
            if any(c.match(f) for c in collapse):
                continue
            if fl in colour_f:
                colour = fl
                continue
            if style_re.fullmatch(f):
                style = f.lower()
                continue
            kept.append(f)
        key = (group, pack, tuple(kept), stem.lower())
        e = groups.setdefault(key, {"exts": set(), "media": set(), "nonprev": 0, "colours": set(), "styles": set(),
                                    "w": None, "h": None, "stem": stem, "glb": None, "n": 0, "prev": 0})
        e["exts"].add(ext)
        e["n"] += 1
        if ext in unit_ext:
            e["media"].add(unit_ext[ext])
            if is_prev:
                e["prev"] += 1
            else:
                e["nonprev"] += 1
                if e["w"] is None and w:
                    e["w"], e["h"] = w, h
        if colour:
            e["colours"].add(colour)
        if style:
            e["styles"].add(style)
        if ext == "glb" and not e["glb"]:
            e["glb"] = rel
    # glb facts (resumable cache)
    cache_p = os.path.join(args.out, "kenney_glb_facts.json")
    cache = json.load(open(cache_p)) if os.path.exists(cache_p) else {}
    todo = [e["glb"] for e in groups.values() if e["glb"] and e["glb"] not in cache]
    t0, done = time.time(), 0
    if not args.no_glb:
        for rel in todo:
            if time.time() - t0 > args.glb_budget_s:
                break
            try:
                cache[rel] = read_glb_facts(os.path.join(args.assets_root, KENNEY_DIR, rel))
            except OSError:
                cache[rel] = None
            done += 1
        json.dump(cache, open(cache_p, "w"))
    glb_remaining = sum(1 for e in groups.values() if e["glb"] and e["glb"] not in cache)
    units = []
    for (group, pack, kept, stem), e in sorted(groups.items()):
        if not e["media"]:
            orphan["companion-only"] += 1
            continue
        if e["nonprev"] == 0:
            excl["preview-only"] += 1
            continue
        gshort = {"2D assets": "2D", "3D assets": "3D", "UI assets": "UI"}.get(group, group)
        key = "kenney:" + "/".join([gshort, pack] + list(kept) + [e["stem"]])
        u = Unit("kenney", key)
        content, colours, variants = rules.tokenize(e["stem"])
        is_audio = "audio" in e["media"]
        # ---- kind
        mk = e["media"]
        kind_hits, kind_roles_l = [], []
        if "model" in mk:
            u.kind, u.kind_conf, u.kind_rule = "model", 1.0, "ext:model"
        elif is_audio:
            u.kind, u.kind_conf, u.kind_rule = "audio", 1.0, "ext:audio"
        elif "font" in mk:
            u.kind, u.kind_conf, u.kind_rule = "font", 1.0, "ext:font"
        else:
            for kd, toks in pub["kind_tokens"].items():
                for t in content + variants:
                    if t in toks:
                        kind_hits.append((t, kd))
            for f in reversed(kept):
                if f.lower() in kind_roles:
                    kind_roles_l.append((kind_roles[f.lower()], "folder:" + f.lower()))
                    break
            gk = pub["group_kind"].get(group)
            # a folder role is more specific than the group role and replaces it
            if gk and not kind_roles_l:
                kind_roles_l.append((gk, "group"))
            pk = first_regex(pub["pack_kind"], pack)
            if pk:
                kind_roles_l.append((pk, "pack"))
            # ui group + 2D: svg in Icons stays icon through group role
            if "xml" in e["exts"] and kind_roles_l and kind_roles_l[0][0] == "sheet":
                kind_roles_l.append(("sheet", "fact:atlas-xml"))
            u.kind, u.kind_conf, u.kind_rule = resolve(kind_hits, kind_roles_l)
            if u.kind is None:
                u.kind, u.kind_conf, u.kind_rule = "sprite", 0.5, "default"
        # ---- category
        dom = "audio" if is_audio else "visual"
        roles = []
        for f in reversed(kept):
            c = pub["folder_roles"].get(f.lower())
            if c:
                roles.append((c, "folder:" + f.lower()))
                break
        pr = first_regex(pub["pack_roles"], pack)
        if pr:
            roles.append((pr, "pack"))
        gl = cache.get(e["glb"]) if e["glb"] else None
        if gl and gl["skins"] and gl["meshes"] and roles and roles[0][0] in ("character", "creature"):
            roles.append((roles[0][0], "fact:skin"))
        u.cat, u.cat_conf, u.cat_rule = rules.category(u.kind, content, dom, None, roles, pack, list(kept))
        if u.kind in rules.kind_only:
            u.cat = None
        finish_unit(rules, u)
        u.content = content
        # ---- facets
        fc = {}
        if e["colours"] or colours:
            fc["colour"] = (sorted(e["colours"]) + colours)[0]
        st = None
        if group == "3D assets" or "model" in mk:
            st = "low-poly"
        if re.search(r"Pixel|Micro|Tiny|Pico|Roguelike|Monochrome", pack):
            st = "pixel"
        if "1-Bit" in pack:
            st = "1-bit"
        if "svg" in e["exts"] or "Vector" in pack:
            st = st or "flat-vector"
        if st:
            fc["style"] = st
        th = first_regex(pub["pack_theme"], pack)
        if th:
            fc["theme"] = th
        if "model" in mk or group == "3D assets":
            fc["perspective"] = "3d"
        elif re.search(r"Isometric|Axonometric", pack):
            fc["perspective"] = "isometric"
        elif re.search(r"Topdown|Top-down|Top Down", pack):
            fc["perspective"] = "top-down"
        elif re.search(r"Platformer", pack):
            fc["perspective"] = "side"
        if gl:
            if gl["skins"]:
                fc["rigged"] = True
            if gl["animations"]:
                fc["animated"] = True
        if variants:
            fc["variant"] = "_".join(variants)
        u.facets = fc
        if is_audio:
            fam_tokens = [t for t in content]
        else:
            fam_tokens = content
        u.family = "/".join(["kenney", gshort, pack] + list(kept) + ["_".join(fam_tokens) or e["stem"].lower()])
        u.extra = {"formats": sorted(e["exts"]), "glb_facts": bool(gl), "files": e["n"]}
        units.append(u)
        strict.add((group, pack, stem))
    info = {"paths_total": len(paths), "excluded": dict(excl), "orphan_companions": dict(orphan),
            "units_strict_pack_basename": len(strict), "glb_total": sum(1 for e in groups.values() if e["glb"]),
            "glb_read_this_run": done, "glb_remaining": glb_remaining,
            "yaml_files": len(yamls), "yaml_asset_count_sum": sum(y[1] for y in yamls)}
    return units, info


# --------------------------------------------------------------------------- LimeZu
SINGLE_RE = re.compile(r"^ME_Singles_(.+?)_(\d\dx\d\d)_(.+)$")


def run_limezu(args, rules):
    pub = rules.pub
    pdir = os.path.join(args.assets_root, INDEX_REL, "assets/modern-exteriors-win/packs")
    recs = []
    for f in sorted(glob.glob(os.path.join(pdir, "*.yaml"))):
        d = load_yaml(f)
        for a in d["assets"]:
            im = a.get("image") or {}
            recs.append((a["relative_path"], a.get("format"), im.get("width"), im.get("height")))
    excl, gifs = collections.Counter(), collections.Counter()
    singles = {}
    sheets = {}
    unit_by_path = {}
    for rel, fmt, w, h in recs:
        parts = rel.split("/")
        fname = parts[-1]
        stem, ext = os.path.splitext(fname)
        ext = ext.lower().lstrip(".")
        sizefolder = parts[0]
        szm = re.search(r"(\d\dx\d\d)$", sizefolder)
        size = szm.group(1) if szm else None
        if ext in pub["excluded_exts"] or stem.lower() in pub["excluded_names"]:
            excl[ext or stem] += 1
            continue
        if ext == "gif":
            gifs["gif preview"] += 1
            continue
        m = SINGLE_RE.match(stem)
        if m and ext == "png" and ("Singles" in rel):
            theme, sz, name = m.group(1), m.group(2), m.group(3)
            k = (theme, name)
            e = singles.setdefault(k, {"sizes": set(), "srcs": set(), "w": None, "h": None})
            e["sizes"].add(sz)
            e["srcs"].add("complete" if "Complete_Singles" in rel else "sorter")
            if sz == "16x16" and w:
                e["w"], e["h"] = w, h
            elif e["w"] is None and w:
                e["w"], e["h"] = w, h
            unit_by_path[rel] = k
            continue
        # sheets: everything else that is a png
        if ext == "png":
            sub = "/".join(p for p in parts[1:-1])
            sub = re.sub(r"_?\d\dx\d\d", "", sub)
            nm = re.sub(r"_?\d\dx\d\d", "", stem)
            k = (sub, nm)
            e = sheets.setdefault(k, {"sizes": set(), "area16": None})
            e["sizes"].add(size)
            if size == "16x16" and w:
                e["area16"] = w * h
            elif e["area16"] is None and w and size:
                n = int(size.split("x")[0])
                e["area16"] = (w * h) * (16 / n) ** 2
        else:
            excl["other:" + ext] += 1
    units = []
    for (theme, name), e in sorted(singles.items()):
        key = "limezu:%s/%s" % (theme, name)
        u = Unit("limezu", key)
        content, colours, variants = rules.tokenize(name)
        ts = 16
        thinfo = pub["themes"].get(theme, {})
        # kind
        if theme in pub["tile_themes"] and e["w"] == ts and e["h"] == ts:
            u.kind, u.kind_conf, u.kind_rule = "tile", 1.0, "fact:grid-1x1"
        else:
            u.kind, u.kind_conf, u.kind_rule = "sprite", 0.9, "grammar:singles"
        roles = []
        if thinfo.get("role"):
            roles.append((thinfo["role"], "folder:" + theme))
        u.cat, u.cat_conf, u.cat_rule = rules.category(u.kind, content, "visual", pub["dictionary_overrides"].get(theme), roles, "limezu", [])
        finish_unit(rules, u)
        u.content = content
        fc = {"style": "pixel", "perspective": "top-down", "tile_size": ts}
        if thinfo.get("theme"):
            fc["theme"] = thinfo["theme"]
        if colours:
            fc["colour"] = colours[0]
        if variants:
            fc["variant"] = "_".join(variants)
        u.facets = fc
        u.family = "limezu/%s/%s" % (theme, "_".join(content) or name.lower())
        u.extra = {"sizes": sorted(e["sizes"]), "srcs": sorted(e["srcs"]), "w": e["w"], "h": e["h"]}
        units.append(u)
    sheet_units, bound = [], 0
    for (sub, nm), e in sorted(sheets.items()):
        key = "limezu:sheet/%s/%s" % (sub.replace("ME_Theme_Sorter", "Sorter").replace("Character_Generator_Addons", "CharGen").replace("Animated", "Anim"), nm)
        u = Unit("limezu", key)
        u.kind, u.kind_conf, u.kind_rule = "sheet", 0.7, "folder:sheet"
        if re.search(r"sheet|Tileset|Terrains$|^Animated|Vehicles", sub + nm, re.I) or True:
            u.kind_conf = 0.9
            u.kind_rule = "grammar:non-single-png"
        u.extra = {"sizes": sorted(x for x in e["sizes"] if x), "area16": e["area16"], "kind_only": True}
        u.facets = {"style": "pixel"}
        u.family = key
        if e["area16"]:
            bound += e["area16"] / 256.0
        sheet_units.append(u)
    # oracle: annotated paths
    ann = load_yaml(os.path.join(args.assets_root, INDEX_REL, "annotations/modern-exteriors-win.yaml"))
    by_key = {u.key: u for u in units}
    expect = []
    for s in (ann.get("sets") or {}).values():
        exp = {"building", "building-part"}
        for m in s.get("members", []):
            expect.append((m["relative_path"], exp, "set:" + s["kind"]))
    for t in ann.get("tiles", []):
        role = t["terrain_role"]
        exp = {"terrain"} if role.startswith("grass") else {"road-path", "terrain"}
        expect.append((t["relative_path"], exp, "tile:" + role))
    orc = {"annotated": len(expect), "matched_unit": 0, "classified_0.9": 0, "classified_0.7": 0, "agree_0.7": 0,
           "disagree_0.7": [], "residual_0.7": 0}
    for rel, exp, why in expect:
        k = unit_by_path.get(rel)
        u = by_key.get("limezu:%s/%s" % k) if k else None
        if not u:
            continue
        orc["matched_unit"] += 1
        c7 = u.cat and u.kind_conf >= 0.7 and u.cat_conf >= 0.7
        c9 = u.cat and u.kind_conf >= 0.9 and u.cat_conf >= 0.9
        orc["classified_0.9"] += bool(c9)
        orc["classified_0.7"] += bool(c7)
        if not c7:
            orc["residual_0.7"] += 1
        elif u.cat in exp:
            orc["agree_0.7"] += 1
        else:
            orc["disagree_0.7"].append([u.key, u.cat, sorted(exp), why])
    n_gif_units = len({(re.sub(r'_?\d\dx\d\d', '', os.path.splitext(r[0].split('/')[-1])[0])) for r in recs if r[1] == "gif"})
    info = {"paths_total": len(recs), "excluded": dict(excl), "gif_previews": gifs["gif preview"],
            "gif_distinct_names": n_gif_units, "singles_paths": len(unit_by_path), "sheets": len(sheet_units),
            "sheet_tiles_upper_bound_16px_sets": round(bound), "region_classification": "not attempted (Phase 5 slicer)",
            "annotation_oracle": orc,
            "curated_groups_oracle": "not run (curated groups are sheet-region/tile-coordinate level; see report)"}
    return units, sheet_units, info


# --------------------------------------------------------------------------- reporting
def unit_record(u):
    return {"id": "u" + sha1(u.pack + "|" + u.key)[:10], "pack": u.pack, "unit_key": u.key, "family": u.family,
            "kind": u.kind, "kind_conf": u.kind_conf, "kind_rule": u.kind_rule, "category": u.cat,
            "cat_conf": u.cat_conf, "cat_rule": u.cat_rule, "facets": u.facets, "extra": u.extra,
            "tokens": u.content}


def is_classified(u, t):
    return bool(u.cat) and u.kind_conf >= t and u.cat_conf >= t and u.kind in u_allowed(u)


_ALLOWED = {}


def u_allowed(u):
    return _ALLOWED.get(u.cat, ())


def coverage(units, kind_only_units):
    out = {"units_classifiable": len(units), "kind_only_units": len(kind_only_units)}
    fams = {u.family for u in units}
    out["families"] = len(fams)
    for t in THRESHOLDS:
        res = [u for u in units if not is_classified(u, t)]
        rf = {u.family for u in res}
        out["T%.1f" % t] = {
            "classified": len(units) - len(res), "classified_pct": round(100.0 * (len(units) - len(res)) / max(len(units), 1), 2),
            "residual": len(res), "residual_pct": round(100.0 * len(res) / max(len(units), 1), 2),
            "residual_families": len(rf), "residual_families_pct": round(100.0 * len(rf) / max(len(fams), 1), 2),
            "tier3_sheets_of_24_families": math.ceil(len(rf) / 24)}
    fc = collections.Counter()
    for u in units + kind_only_units:
        for k in u.facets:
            fc[k] += 1
    n = max(len(units) + len(kind_only_units), 1)
    out["facet_coverage_pct"] = {k: round(100.0 * v / n, 1) for k, v in sorted(fc.items())}
    out["units_with_any_content_facet_pct"] = round(100.0 * sum(1 for u in units + kind_only_units if set(u.facets) & {"theme", "style", "colour", "perspective"}) / n, 1)
    return out


def sample_rows(units, pack):
    classified = sorted((u for u in units if is_classified(u, 0.7)), key=lambda u: sha1(u.key))[:100]
    resid = sorted((u for u in units if not is_classified(u, 0.7)), key=lambda u: sha1(u.key))[:30]
    rows = []
    for flag, lst in ((0, classified), (1, resid)):
        for u in lst:
            rows.append([("u" + sha1(u.pack + "|" + u.key)[:8]), pack, u.key[:80], u.kind or "", u.cat or "",
                         ("k:%s|c:%s" % (u.kind_rule, u.cat_rule))[:60], "%.1f" % u.conf(), flag])
    return rows


def holdout_rows(units, pack, out_dir, n=50):
    """Next n classified (T>=0.7) units by sha1(unit key) whose ids are not in the
    round-1 sample (out/sample.round1.csv)."""
    used = set()
    fp = os.path.join(out_dir, "sample.round1.csv")
    if os.path.exists(fp):
        used = {r[0] for r in list(csv.reader(open(fp, newline="")))[1:]}
    rows = []
    for u in sorted((u for u in units if is_classified(u, 0.7)), key=lambda u: sha1(u.key)):
        uid = "u" + sha1(u.pack + "|" + u.key)[:8]
        if uid in used:
            continue
        rows.append([uid, pack, u.key[:80], u.kind or "", u.cat or "", ("k:%s|c:%s" % (u.kind_rule, u.cat_rule))[:60], "%.1f" % u.conf(), 0])
        if len(rows) == n:
            break
    return rows


def render_report(out_dir):
    L = ["# S4 rules-only coverage: draft report (generated; do not edit)", ""]
    sums = {}
    for p in ("kaykit", "kenney", "limezu"):
        fp = os.path.join(out_dir, p + ".summary.json")
        if os.path.exists(fp):
            sums[p] = json.load(open(fp))
    L += ["## Coverage", "",
          "| pack | units (classifiable) | kind-only (sheets etc.) | families | classified T=0.9 | residual T=0.9 | classified T=0.7 | residual T=0.7 | facet >=1 |",
          "|---|---|---|---|---|---|---|---|---|"]
    for p, s in sums.items():
        c = s["coverage"]
        L.append("| %s | %d | %d | %d | %d (%.1f%%) | %d (%.1f%%) | %d (%.1f%%) | %d (%.1f%%) | %.1f%% |" % (
            p, c["units_classifiable"], c["kind_only_units"], c["families"],
            c["T0.9"]["classified"], c["T0.9"]["classified_pct"], c["T0.9"]["residual"], c["T0.9"]["residual_pct"],
            c["T0.7"]["classified"], c["T0.7"]["classified_pct"], c["T0.7"]["residual"], c["T0.7"]["residual_pct"],
            c["units_with_any_content_facet_pct"]))
    L += ["", "## Tier-3 size (residual families; ceil(families/24) sheets)", "",
          "| pack | T | residual units | residual families | sheets |", "|---|---|---|---|---|"]
    for p, s in sums.items():
        for t in ("T0.9", "T0.7"):
            c = s["coverage"][t]
            L.append("| %s | %s | %d | %d | %d |" % (p, t[1:], c["residual"], c["residual_families"], c["tier3_sheets_of_24_families"]))
    for p, s in sums.items():
        L += ["", "## %s details" % p, "", "```json", json.dumps(s["info"], indent=1)[:6000], "```"]
        L += ["", "Top-30 residual tokens (T=0.7, units containing token, dictionary-unmatched):", "",
              ", ".join("%s:%d" % (t, n) for t, n in s["residual_tokens"]), ""]
    open(os.path.join(out_dir, "report-draft.md"), "w").write("\n".join(L) + "\n")


def merge_samples(out_dir):
    rows = [["id", "pack", "unit_key", "kind", "category", "rule_id", "confidence", "residual"]]
    for p in ("kaykit", "kenney", "limezu"):
        fp = os.path.join(out_dir, "sample.%s.csv" % p)
        if os.path.exists(fp):
            rows += list(csv.reader(open(fp, newline="")))[1:]
    with open(os.path.join(out_dir, "sample.csv"), "w", newline="") as fh:
        csv.writer(fh).writerows(rows)
    return len(rows) - 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pack", required=True, choices=["kaykit", "kenney", "limezu"])
    ap.add_argument("--assets-root", required=True)
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    ap.add_argument("--rules-dir", default=os.path.join(HERE, "rules"))
    ap.add_argument("--check-counts", action="store_true")
    ap.add_argument("--no-glb", action="store_true")
    ap.add_argument("--glb-budget-s", type=float, default=140.0)
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    if args.check_counts:
        return check_counts(args)
    rules = Rules(args.pack, args.rules_dir)
    _ALLOWED.update(rules.allowed)
    sheets = []
    if args.pack == "kaykit":
        units, info = run_kaykit(args, rules)
    elif args.pack == "kenney":
        units, info = run_kenney(args, rules)
    else:
        units, sheets, info = run_limezu(args, rules)
    classifiable = [u for u in units if not u.extra.get("kind_only") and u.kind not in rules.kind_only]
    kind_only = [u for u in units if u not in classifiable] + sheets
    cov = coverage(classifiable, kind_only)
    info["kind_only_by_kind"] = dict(collections.Counter(u.kind for u in kind_only))
    # residual tokens
    dall = rules.dictionary("visual")
    dall.update(rules.dictionary("audio"))
    rt = collections.Counter()
    for u in classifiable:
        if not is_classified(u, 0.7):
            for t in set(u.content):
                if t not in dall:
                    rt[t] += 1
    with open(os.path.join(args.out, args.pack + ".units.ndjson"), "w") as fh:
        for u in classifiable + kind_only:
            fh.write(json.dumps(unit_record(u)) + "\n")
    summary = {"coverage": cov, "info": info, "residual_tokens": rt.most_common(30),
               "rule_usage": dict(collections.Counter((u.cat_rule.split(":")[0] if u.cat_rule else "none") for u in classifiable))}
    json.dump(summary, open(os.path.join(args.out, args.pack + ".summary.json"), "w"), indent=1)
    rows = sample_rows(classifiable, args.pack)
    with open(os.path.join(args.out, "sample.%s.csv" % args.pack), "w", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(["id", "pack", "unit_key", "kind", "category", "rule_id", "confidence", "residual"])
        w.writerows(rows)
    hrows = holdout_rows(classifiable, args.pack, args.out)
    hdr = ["id", "pack", "unit_key", "kind", "category", "rule_id", "confidence", "residual"]
    with open(os.path.join(args.out, "sample-holdout.%s.csv" % args.pack), "w", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(hdr)
        w.writerows(hrows)
    allh = [hdr]
    for p in ("kaykit", "kenney", "limezu"):
        fp = os.path.join(args.out, "sample-holdout.%s.csv" % p)
        if os.path.exists(fp):
            allh += list(csv.reader(open(fp, newline="")))[1:]
    with open(os.path.join(args.out, "sample-holdout.csv"), "w", newline="") as fh:
        csv.writer(fh).writerows(allh)
    n = merge_samples(args.out)
    render_report(args.out)
    print(json.dumps(cov, indent=1))
    print("sample rows total:", n)


if __name__ == "__main__":
    main()
