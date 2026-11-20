// In-browser search for the mock backend. The grammar is Iconarium's (contract §7, ported in S5
// as spikes/s5-scale/bench/src/query.rs): words AND as case-insensitive substrings, "phrases",
// -exclusions, unquoted */? globs (path glob when '/' is present, anchored at any directory,
// a leading '/' anchors at the pack root), `re:` over the rest of the query, empty = everything
// in path order. Ranking is a simplified version of the §7 weights (exact 1000, name word 60,
// prefix 52, substring 45, path 30, title 20, text 15, desc 10, ids 5; ties by path order).
import { BackendFault } from "../errors";
import type { FacetGroup, FilterSpec } from "../types";
import { FLAG, groupOf, groupTables, KIND_PARENTS, type MockAsset, type MockPack } from "./generate";

export type Term =
  | { kind: "plain"; text: string; negated: boolean; quoted: boolean }
  | { kind: "glob"; re: RegExp; path: boolean; text: string; negated: boolean };

export type ParsedQuery = { kind: "empty" } | { kind: "regex"; re: RegExp; pattern: string } | { kind: "terms"; terms: Term[] };

export function normalizeText(s: string): string {
  return s.toLowerCase().replace(/\s+/g, " ").trim();
}

export function globToRegExp(glob: string, path: boolean): RegExp {
  let g = glob;
  if (path) {
    if (g.startsWith("/")) g = g.slice(1);
    else if (!g.startsWith("**")) g = "**/" + g;
  }
  try {
    return new RegExp("^" + convert(g) + "$", "i");
  } catch (e) {
    if (e instanceof BackendFault) throw e;
    throw new BackendFault("invalid", `invalid glob '${glob}'`);
  }
}

function convert(g: string): string {
  let src = "";
  for (let i = 0; i < g.length; i++) {
    const c = g[i];
    if (c === "\\" && i + 1 < g.length) {
      src += esc(g[++i]);
    } else if (c === "*") {
      if (g[i + 1] === "*") {
        const prevSlash = i === 0 || g[i - 1] === "/";
        if (prevSlash && g[i + 2] === "/") {
          src += "(?:.*/)?";
          i += 2;
        } else if (prevSlash && i + 2 === g.length) {
          src += ".*";
          i += 1;
        } else {
          src += "[^/]*";
          i += 1;
        }
      } else src += "[^/]*";
    } else if (c === "?") src += "[^/]";
    else if (c === "[") {
      const end = g.indexOf("]", i + 2);
      if (end < 0) throw new BackendFault("invalid", "invalid glob: unclosed character class");
      let body = g.slice(i + 1, end);
      const neg = body.startsWith("!") || body.startsWith("^");
      if (neg) body = body.slice(1);
      src += `[${neg ? "^" : ""}${body.replace(/[\\\]]/g, "\\$&")}]`;
      i = end;
    } else if (c === "{") {
      const end = g.indexOf("}", i);
      if (end < 0) throw new BackendFault("invalid", "invalid glob: unclosed alternate group");
      src += "(?:" + g.slice(i + 1, end).split(",").map(convert).join("|") + ")";
      i = end;
    } else src += esc(c);
  }
  return src;
}

const esc = (c: string) => c.replace(/[.+^${}()|[\]\\*?]/g, "\\$&");

export function compileRegex(pattern: string): RegExp {
  try {
    return new RegExp(pattern, "i");
  } catch (e) {
    const msg = e instanceof Error ? e.message.replace(/^Invalid regular expression: /, "") : String(e);
    throw new BackendFault("invalid", `invalid regex: ${msg}`);
  }
}

export function parseQuery(raw: string): ParsedQuery {
  const q = raw.normalize("NFC").trim();
  if (q.length >= 3 && q.slice(0, 3).toLowerCase() === "re:") {
    const pat = q.slice(3).trim();
    return pat ? { kind: "regex", re: compileRegex(pat), pattern: pat } : { kind: "empty" };
  }
  const terms: Term[] = [];
  let i = 0;
  while (i < q.length) {
    if (/\s/.test(q[i])) {
      i++;
      continue;
    }
    let negated = false;
    if (q[i] === "-" && i + 1 < q.length && !/\s/.test(q[i + 1])) {
      negated = true;
      i++;
    }
    const quoted = q[i] === '"';
    let text: string;
    if (quoted) {
      const end = q.indexOf('"', i + 1);
      text = end < 0 ? q.slice(i + 1) : q.slice(i + 1, end);
      i = end < 0 ? q.length : end + 1;
    } else {
      let j = i;
      while (j < q.length && !/\s/.test(q[j])) j++;
      text = q.slice(i, j);
      i = j;
    }
    text = normalizeText(text);
    if (!text) continue;
    if (!quoted && /[*?]/.test(text)) {
      const path = text.includes("/");
      terms.push({ kind: "glob", re: globToRegExp(text, path), path, text, negated });
    } else terms.push({ kind: "plain", text, negated, quoted });
  }
  return terms.length ? { kind: "terms", terms } : { kind: "empty" };
}

/** Lower-cased search fields per asset. Low-cardinality fields are interned (id -> table). */
export interface SearchIndex {
  assets: readonly MockAsset[];
  packs: ReadonlyMap<string, MockPack>;
  titles: string[];
  titleId: Uint32Array;
  texts: string[];
  textId: Uint32Array;
  descs: string[];
  descId: Uint32Array;
  /** Built on first use: the names as one string for native substring scans. */
  big?: { name: string; starts: Uint32Array };
  /** Present when every asset is a generated one (group = pack/kind/category/format set). */
  groups?: { id: Uint8Array; sub: Uint8Array; flags: Uint8Array };
}

function interner() {
  const map = new Map<string, number>();
  const list: string[] = [];
  return {
    list,
    id(s: string): number {
      let v = map.get(s);
      if (v === undefined) {
        v = list.length;
        map.set(s, v);
        list.push(s);
      }
      return v;
    },
  };
}

export function buildIndex(assets: readonly MockAsset[], packs: readonly MockPack[]): SearchIndex {
  const pm = new Map(packs.map((p) => [p.pack, p] as const));
  const n = assets.length;
  const ti = interner();
  const xi = interner();
  const di = interner();
  const titleId = new Uint32Array(n);
  const textId = new Uint32Array(n);
  const descId = new Uint32Array(n);
  const gid = new Uint8Array(n);
  const sid = new Uint8Array(n);
  const fid = new Uint8Array(n);
  let generated = n > 0;
  for (let i = 0; i < n; i++) {
    const a = assets[i];
    titleId[i] = ti.id(normalizeText(`${pm.get(a.pack)?.title ?? a.pack} ${a.subpack ?? ""}`));
    textId[i] = xi.id(a.tags.join(" ").toLowerCase());
    descId[i] = di.id(normalizeText(`${a.kind} ${a.category} ${a.facets.map((f) => f[1]).join(" ")}`));
    const g = groupOf(a);
    if (g === undefined) generated = false;
    else {
      gid[i] = g;
      sid[i] = (a as unknown as { subIndex: number }).subIndex;
      fid[i] = (a as unknown as { flagBits: number }).flagBits;
    }
  }
  return { assets, packs: pm, titles: ti.list, titleId, texts: xi.list, textId, descs: di.list, descId, groups: generated ? { id: gid, sub: sid, flags: fid } : undefined };
}

const lowerName = (a: MockAsset) => (a.name === a.name.toLowerCase() ? a.name : a.name.normalize("NFC").toLowerCase());

function ensureBig(ix: SearchIndex): { name: string; starts: Uint32Array } {
  if (ix.big) return ix.big;
  const n = ix.assets.length;
  const starts = new Uint32Array(n + 1);
  const parts: string[] = new Array(n);
  let off = 0;
  for (let i = 0; i < n; i++) {
    const v = lowerName(ix.assets[i]);
    parts[i] = v;
    starts[i] = off;
    off += v.length + 1;
  }
  starts[n] = off;
  return (ix.big = { name: parts.join("\n") + "\n", starts });
}

/**
 * Assets that can possibly match the plain term `t` (a superset; `matchAsset` decides), found with
 * native substring scans over the names plus per-group tables, or null when a full scan is needed
 * (terms that span the path separators, exact ids, hand-built corpora).
 */
function candidates(ix: SearchIndex, t: string): Uint8Array | null {
  if (!ix.groups || t.includes("/") || t.includes(".") || t.startsWith("ast_")) return null;
  const n = ix.assets.length;
  const mark = new Uint8Array(n);
  const { name, starts } = ensureBig(ix);
  let pos = 0;
  for (;;) {
    const at = name.indexOf(t, pos);
    if (at < 0) break;
    let lo = 0;
    let hi = n - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid] <= at) lo = mid;
      else hi = mid - 1;
    }
    mark[lo] = 1;
    pos = starts[lo + 1];
  }
  const tOk = ix.titles.map((s) => s.includes(t));
  const xOk = ix.texts.map((s) => s.includes(t));
  const dOk = ix.descs.map((s) => s.includes(t));
  const info = groupTables();
  const gOk = info.map((g) => g.slug.includes(t) || g.formats.some((f) => f.includes(t)));
  const dirOk = info.map((g) => g.dirs.map((d) => d.includes(t)));
  const { id: gid, sub } = ix.groups;
  for (let i = 0; i < n; i++) {
    if (mark[i]) continue;
    if (tOk[ix.titleId[i]] || xOk[ix.textId[i]] || dOk[ix.descId[i]] || gOk[gid[i]] || dirOk[gid[i]][sub[i]]) mark[i] = 1;
  }
  return mark;
}

export type MatchField = "name" | "path" | "title" | "tag" | "desc" | "id";
const FIELD_RANK: Record<MatchField, number> = { name: 0, path: 1, title: 2, tag: 3, desc: 4, id: 5 };

interface Hit {
  field: MatchField;
  weight: number;
}

function hitPlain(ix: SearchIndex, i: number, t: string): Hit | null {
  const name = lowerName(ix.assets[i]);
  if (name === t) return { field: "name", weight: 1000 };
  const at = name.indexOf(t);
  if (at >= 0) {
    if (at === 0) return { field: "name", weight: 52 };
    const before = name[at - 1];
    const after = name[at + t.length];
    const sep = (c: string | undefined) => c === undefined || c === "_" || c === "-" || c === "." || c === " ";
    return { field: "name", weight: sep(before) && sep(after) ? 60 : 45 };
  }
  const a = ix.assets[i];
  for (const p of a.paths) if (p.toLowerCase().includes(t)) return { field: "path", weight: 30 };
  if (ix.titles[ix.titleId[i]].includes(t)) return { field: "title", weight: 20 };
  if (ix.texts[ix.textId[i]].includes(t)) return { field: "tag", weight: 15 };
  if (ix.descs[ix.descId[i]].includes(t)) return { field: "desc", weight: 10 };
  if (a.handle.includes(t) || a.id.toLowerCase() === t) return { field: "id", weight: 5 };
  return null;
}

function hitGlob(ix: SearchIndex, i: number, t: Extract<Term, { kind: "glob" }>): Hit | null {
  if (t.path) {
    for (const p of ix.assets[i].paths) if (t.re.test(p.toLowerCase())) return { field: "path", weight: 30 };
    return null;
  }
  return t.re.test(lowerName(ix.assets[i])) ? { field: "name", weight: 45 } : null;
}

function hitRegex(ix: SearchIndex, i: number, re: RegExp): Hit | null {
  const a = ix.assets[i];
  if (re.test(lowerName(a))) return { field: "name", weight: 45 };
  for (const p of a.paths) if (re.test(p.toLowerCase())) return { field: "path", weight: 30 };
  if (re.test(ix.titles[ix.titleId[i]])) return { field: "title", weight: 20 };
  if (re.test(ix.texts[ix.textId[i]])) return { field: "tag", weight: 15 };
  if (re.test(ix.descs[ix.descId[i]])) return { field: "desc", weight: 10 };
  if (re.test(a.handle)) return { field: "id", weight: 5 };
  return null;
}

/** Score (null = no match) and the weakest matching field of the positive terms. */
export function matchAsset(ix: SearchIndex, i: number, pq: ParsedQuery): { score: number; field: MatchField | null } | null {
  if (pq.kind === "empty") return { score: 0, field: null };
  if (pq.kind === "regex") {
    const h = hitRegex(ix, i, pq.re);
    return h ? { score: h.weight, field: h.field } : null;
  }
  let score = 0;
  let weakest: MatchField | null = null;
  for (const t of pq.terms) {
    const h = t.kind === "plain" ? hitPlain(ix, i, t.text) : hitGlob(ix, i, t);
    if (t.negated) {
      if (h) return null;
      continue;
    }
    if (!h) return null;
    score += h.weight;
    if (weakest === null || FIELD_RANK[h.field] > FIELD_RANK[weakest]) weakest = h.field;
  }
  return { score, field: weakest };
}

interface ResolvedFilters {
  nothing: boolean;
  packs: Set<string> | null;
  subpacks: Set<string> | null;
  kinds: Set<string> | null;
  categories: Set<string> | null;
  tags: string[];
  formats: Set<string> | null;
  licenses: Set<string> | null;
  rigged: boolean | null;
  animated: boolean | null;
  tile: number | null;
  folder: string | null;
  facets: [string, string][];
  status: "active" | "tombstoned" | "any";
}

const setOf = (a: string[] | undefined) => (a && a.length ? new Set(a.map((s) => s.toLowerCase())) : null);

export function resolveFilters(f: FilterSpec): ResolvedFilters {
  return {
    nothing: false,
    packs: setOf(f.packs),
    subpacks: setOf(f.subpacks),
    kinds: setOf(f.kinds),
    categories: setOf(f.categories),
    tags: (f.tags ?? []).map((t) => t.toLowerCase()),
    formats: setOf(f.formats),
    licenses: setOf(f.licenses),
    rigged: f.rigged ?? null,
    animated: f.animated ?? null,
    tile: f.tileSize ?? null,
    folder: f.folder ? f.folder.replace(/\/+$/, "").toLowerCase() : null,
    facets: (f.facets ?? []).map(([n, v]) => [n.toLowerCase(), v.toLowerCase()]),
    status: f.status ?? "active",
  };
}

export function kindChain(kind: string): string[] {
  const out = [kind];
  for (let k = kind; KIND_PARENTS[k]; k = KIND_PARENTS[k]) out.push(KIND_PARENTS[k]);
  return out;
}

function assetOk(ix: SearchIndex, i: number, f: ResolvedFilters): boolean {
  const a = ix.assets[i];
  if (f.status === "active" ? !a.active : f.status === "tombstoned" ? a.active : false) return false;
  if (f.packs && !f.packs.has(a.pack)) return false;
  if (f.subpacks && !(a.subpack && f.subpacks.has(a.subpack.toLowerCase()))) return false;
  if (f.kinds && !kindChain(a.kind).some((k) => f.kinds!.has(k))) return false;
  if (f.categories && !f.categories.has(a.category.toLowerCase())) return false;
  if (f.tags.length && !f.tags.every((t) => a.tags.includes(t))) return false;
  if (f.formats && !a.formats.some((x) => f.formats!.has(x))) return false;
  if (f.licenses) {
    const lic = ix.packs.get(a.pack)?.license;
    if (!lic || !f.licenses.has(lic.toLowerCase())) return false;
  }
  if (f.rigged !== null && a.rigged !== f.rigged) return false;
  if (f.animated !== null && a.animated !== f.animated) return false;
  if (f.tile !== null && a.tile !== f.tile) return false;
  if (f.folder !== null) {
    const fo = f.folder;
    if (!ix.assets[i].paths.some((p) => p.toLowerCase().startsWith(fo + "/"))) return false;
  }
  for (const [n, v] of f.facets) if (!a.facets.some(([fn, fv]) => fn.toLowerCase() === n && fv.toLowerCase() === v)) return false;
  return true;
}

/** Ranked rows (score desc, then path order = row order). Throws `invalid` on a bad glob/regex. */
export function searchMock(ix: SearchIndex, query: string, filters: FilterSpec): Uint32Array {
  const pq = parseQuery(query);
  const f = resolveFilters(filters);
  const n = ix.assets.length;
  if (pq.kind === "empty") {
    const out = new Uint32Array(n);
    let k = 0;
    for (let i = 0; i < n; i++) if (assetOk(ix, i, f)) out[k++] = i;
    return out.slice(0, k);
  }
  const rows = new Uint32Array(n);
  const scores = new Int32Array(n);
  let k = 0;
  // A plain positive term narrows the scan to the assets that contain it somewhere.
  const first = pq.kind === "terms" ? pq.terms.find((t) => t.kind === "plain" && !t.negated) : undefined;
  const mark = first && first.kind === "plain" ? candidates(ix, first.text) : null;
  for (let i = 0; i < n; i++) {
    if (mark && !mark[i]) continue;
    if (!assetOk(ix, i, f)) continue;
    const m = matchAsset(ix, i, pq);
    if (!m) continue;
    rows[k] = i;
    scores[k++] = m.score;
  }
  // Counting sort by score (few distinct values), stable in row order.
  const buckets = new Map<number, number[]>();
  for (let j = 0; j < k; j++) {
    let b = buckets.get(scores[j]);
    if (!b) buckets.set(scores[j], (b = []));
    b.push(rows[j]);
  }
  const out = new Uint32Array(k);
  let o = 0;
  for (const s of [...buckets.keys()].sort((a, b) => b - a)) for (const r of buckets.get(s)!) out[o++] = r;
  return out;
}

/** Facet counts over `rows` (same group names as the DTO; `kind` counts include ancestors). */
export function countFacets(ix: SearchIndex, rows: Uint32Array, maxValues = 50): FacetGroup[] {
  const names = ["pack", "kind", "category", "tag", "format", "rigged", "animated", "tileSize", "license", "status"];
  const maps = new Map<string, Map<string, number>>(names.map((n) => [n, new Map()]));
  const add = (g: string, v: string) => {
    let m = maps.get(g);
    if (!m) maps.set(g, (m = new Map()));
    m.set(v, (m.get(v) ?? 0) + 1);
  };
  if (ix.groups) {
    // Generated catalogs: count (group, tag combination, flags) combinations, then expand them.
    const { id: gid, flags } = ix.groups;
    const combos = new Map<number, number>();
    for (let r = 0; r < rows.length; r++) {
      const i = rows[r];
      const key = (ix.textId[i] * 64 + gid[i]) * 8 + flags[i];
      combos.set(key, (combos.get(key) ?? 0) + 1);
    }
    const tables = groupTables();
    const addN = (g: string, v: string, c: number) => {
      let m = maps.get(g);
      if (!m) maps.set(g, (m = new Map()));
      m.set(v, (m.get(v) ?? 0) + c);
    };
    for (const [key, c] of combos) {
      const fl = key % 8;
      const g = tables[Math.floor(key / 8) % 64];
      const text = ix.texts[Math.floor(key / 8 / 64)];
      const pack = [...ix.packs.values()].find((p) => p.pack === g.slug);
      addN("pack", g.slug, c);
      for (const k of kindChain(g.kind)) addN("kind", k, c);
      addN("category", g.category, c);
      for (const t of text.split(" ")) addN("tag", t, c);
      for (const f of g.formats) addN("format", f, c);
      addN("rigged", fl & FLAG.RIGGED ? "true" : "false", c);
      addN("animated", fl & FLAG.ANIMATED ? "true" : "false", c);
      if (g.tile !== null) addN("tileSize", String(g.tile), c);
      if (pack?.license) addN("license", pack.license, c);
      addN("status", fl & FLAG.ACTIVE ? "active" : "tombstoned", c);
      addN("theme", pack?.theme ?? "", c);
    }
  } else
  for (let r = 0; r < rows.length; r++) {
    const a = ix.assets[rows[r]];
    add("pack", a.pack);
    for (const k of kindChain(a.kind)) add("kind", k);
    add("category", a.category);
    for (const t of a.tags) add("tag", t);
    for (const f of a.formats) add("format", f);
    add("rigged", a.rigged ? "true" : "false");
    add("animated", a.animated ? "true" : "false");
    if (a.tile !== null) add("tileSize", String(a.tile));
    const lic = ix.packs.get(a.pack)?.license;
    if (lic) add("license", lic);
    add("status", a.active ? "active" : "tombstoned");
    for (const [n, v] of a.facets) add(n, v);
  }
  const groups: FacetGroup[] = [];
  const order = [...names, ...[...maps.keys()].filter((k) => !names.includes(k)).sort()];
  for (const name of order) {
    const m = maps.get(name)!;
    if (m.size === 0) continue;
    // §19.25.6: formats alphabetical (lowercase, then byte order), never cut below 200 values.
    const byFormat = (a: { value: string }, b: { value: string }) => {
      const x = a.value.toLowerCase();
      const y = b.value.toLowerCase();
      return x < y ? -1 : x > y ? 1 : a.value < b.value ? -1 : a.value > b.value ? 1 : 0;
    };
    const vals = [...m].map(([value, count]) => ({ value, count })).sort(name === "format" ? byFormat : (a, b) => b.count - a.count || (a.value < b.value ? -1 : 1));
    const max = name === "format" ? Math.max(200, maxValues) : maxValues;
    groups.push({ name, values: vals.slice(0, max), other: Math.max(0, vals.length - max) });
  }
  return groups;
}
