// Deterministic, original, generic mock catalog (no data from any commercial pack). Names like
// `crate_wooden_a`; thumbnails are drawn procedurally by `thumbs.ts`.
import type { PackDto } from "../types";

export interface MockAsset {
  row: number;
  id: string;
  handle: string;
  name: string;
  kind: string;
  media: "model" | "image" | "audio";
  pack: string;
  subpack: string | null;
  category: string;
  tags: string[];
  formats: string[];
  /** Pack-relative path per format (same order as `formats`). */
  paths: string[];
  rigged: boolean;
  animated: boolean;
  tile: number | null;
  active: boolean;
  /** Taxonomy facet values, e.g. ["theme", "medieval"]. */
  facets: [string, string][];
  shape: number;
  hue: number;
}

export interface MockPack extends PackDto {
  kinds: string[];
  subpacks: string[];
  theme: string;
}

interface Group {
  kind: string;
  media: MockAsset["media"];
  category: string;
  nouns: string[];
  tags: string[];
  formats: string[];
  root: string;
  rigged?: boolean;
  animated?: boolean;
  tile?: number;
}

const ADJ = ["wooden", "stone", "rusty", "mossy", "iron", "small", "large", "broken", "ornate", "plain", "painted", "old", "mini", "tall", "round", "square"];

const MODEL_FMT = ["gltf", "glb", "fbx", "obj"];

const PACKS: { slug: string; title: string; publisher: string; license: string; theme: string; subpacks: string[]; groups: Group[]; weight: number; commit: boolean }[] = [
  {
    slug: "dungeon-kit",
    title: "Dungeon Kit",
    publisher: "Example Studio",
    license: "CC0-1.0",
    theme: "medieval",
    subpacks: ["interior", "props"],
    weight: 3,
    commit: true,
    groups: [
      { kind: "model", media: "model", category: "prop", nouns: ["crate", "barrel", "chest", "torch", "table", "chair", "bucket", "bookshelf", "candle", "banner"], tags: ["prop", "wood", "furniture", "lowpoly"], formats: MODEL_FMT, root: "models" },
      { kind: "model", media: "model", category: "structure", nouns: ["wall", "pillar", "arch", "stairs", "door", "floor", "gate", "bridge"], tags: ["structure", "stone", "modular", "lowpoly"], formats: MODEL_FMT, root: "models" },
    ],
  },
  {
    slug: "forest-pack",
    title: "Forest Pack",
    publisher: "Example Studio",
    license: "CC0-1.0",
    theme: "nature",
    subpacks: [],
    weight: 2,
    commit: true,
    groups: [{ kind: "model", media: "model", category: "vegetation", nouns: ["tree", "pine", "bush", "rock", "log", "mushroom", "fern", "stump"], tags: ["nature", "vegetation", "lowpoly", "outdoor"], formats: MODEL_FMT, root: "models" }],
  },
  {
    slug: "townsfolk-lite",
    title: "Townsfolk Lite",
    publisher: "Placeholder Works",
    license: "CC-BY-4.0",
    theme: "fantasy",
    subpacks: ["adventurers", "villagers"],
    weight: 1,
    commit: false,
    groups: [
      { kind: "animation", media: "model", category: "character", nouns: ["knight", "mage", "rogue", "farmer", "merchant", "guard", "baker", "scout"], tags: ["character", "rigged", "humanoid"], formats: ["glb", "fbx"], root: "models", rigged: true, animated: true },
    ],
  },
  {
    slug: "pixel-tiles-16",
    title: "Pixel Tiles 16",
    publisher: "Placeholder Works",
    license: "CC0-1.0",
    theme: "retro",
    subpacks: [],
    weight: 3,
    commit: true,
    groups: [
      { kind: "image", media: "image", category: "tile", nouns: ["grass", "dirt", "water", "brick", "sand", "snow", "lava", "planks"], tags: ["tile", "pixel", "topdown"], formats: ["png"], root: "tiles", tile: 16 },
      { kind: "sheet", media: "image", category: "tileset", nouns: ["dungeon_sheet", "forest_sheet", "town_sheet", "cave_sheet", "ruins_sheet"], tags: ["tileset", "pixel", "sheet"], formats: ["png"], root: "sheets", tile: 16 },
    ],
  },
  {
    slug: "ui-glyphs",
    title: "UI Glyphs",
    publisher: "Example Studio",
    license: "CC0-1.0",
    theme: "modern",
    subpacks: [],
    weight: 2,
    commit: true,
    groups: [{ kind: "image", media: "image", category: "ui", nouns: ["heart", "coin", "arrow", "gear", "star", "shield_icon", "key_icon", "flag", "bolt"], tags: ["ui", "icon", "hud"], formats: ["png"], root: "icons" }],
  },
  {
    slug: "ambience-sfx",
    title: "Ambience SFX",
    publisher: "Placeholder Works",
    license: "CC-BY-4.0",
    theme: "modern",
    subpacks: [],
    weight: 2,
    commit: false,
    groups: [{ kind: "sfx", media: "audio", category: "sfx", nouns: ["door_creak", "footstep", "chime", "splash", "thud", "click", "rumble", "wind"], tags: ["sfx", "oneshot", "foley"], formats: ["ogg", "wav"], root: "audio" }],
  },
  {
    slug: "chiptune-loops",
    title: "Chiptune Loops",
    publisher: "Example Studio",
    license: "CC0-1.0",
    theme: "retro",
    subpacks: [],
    weight: 1,
    commit: true,
    groups: [{ kind: "music", media: "audio", category: "music", nouns: ["town_theme", "battle_loop", "cave_drone", "menu_jingle", "victory_sting"], tags: ["music", "loop", "chiptune"], formats: ["ogg"], root: "music" }],
  },
];

/** Thumbnail drawing per noun (see thumbs.ts) so a card's picture matches its name. */
const SHAPE: Record<string, number> = {
  crate: 0, chest: 0, table: 0, bookshelf: 0, floor: 0, stairs: 0, chair: 0,
  barrel: 1, bucket: 1, candle: 1, torch: 1,
  tree: 2, pine: 2, bush: 2, fern: 2,
  rock: 3, log: 3, stump: 3, mushroom: 3,
  arch: 4, door: 4, gate: 4, bridge: 4, wall: 4, pillar: 4, banner: 4,
  knight: 6, mage: 6, rogue: 6, farmer: 6, merchant: 6, guard: 6, baker: 6, scout: 6,
  grass: 0, dirt: 0, water: 0, brick: 0, sand: 0, snow: 0, lava: 0, planks: 0,
  coin: 1, heart: 2, star: 3, gear: 4, arrow: 5, flag: 5, bolt: 5, shield_icon: 5, key_icon: 5,
};

export const KIND_PARENTS: Record<string, string> = { animation: "model", sheet: "image", music: "audio", sfx: "audio" };

export function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// ---- ids: a bijection of the row, so no 250k-entry lookup table is needed ----------------------------
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const MUL = 0x9e3779b1; // odd, so invertible mod 2^32
const MUL_INV = (() => {
  let x = MUL; // Newton iteration for the inverse mod 2^32
  for (let i = 0; i < 5; i++) x = Math.imul(x, 2 - Math.imul(MUL, x)) >>> 0;
  return x >>> 0;
})();

export function idForRow(row: number): string {
  const x = Math.imul(row + 1, MUL) >>> 0;
  return "ast_" + encode40(x);
}

function encode40(x: number): string {
  let s = "";
  let v = x;
  for (let k = 0; k < 8; k++) {
    s = CROCKFORD[v % 32] + s;
    v = Math.floor(v / 32);
  }
  return s;
}

/** Inverse of `idForRow`; undefined for ids that are not mock ids. */
export function rowOfId(id: string): number | undefined {
  if (!/^ast_[0-9A-HJKMNP-TV-Z]{8}$/.test(id)) return undefined;
  let v = 0;
  for (const c of id.slice(4)) v = v * 32 + CROCKFORD.indexOf(c);
  if (v >= 2 ** 32) return undefined;
  return ((Math.imul(v >>> 0, MUL_INV) >>> 0) - 1) >>> 0;
}

// ---- compact asset: strings and arrays are derived on access ----------------------------------------
interface FlatGroup extends Group {
  pack: number;
  dirs: string[]; // per sub-pack index (0 = none)
}
const FLAT: FlatGroup[] = [];
const PACK_FACETS: [string, string][][] = PACKS.map((p) => [["theme", p.theme]]);
PACKS.forEach((p, pi) => p.groups.forEach((g) => FLAT.push({ ...g, pack: pi, dirs: ["", ...p.subpacks].map((sp) => [g.root, sp, g.category].filter(Boolean).join("/")) })));

const ACTIVE = 1;
const RIGGED = 2;
const ANIMATED = 4;

class LazyAsset implements MockAsset {
  private tagsOverride?: string[];
  private categoryOverride?: string;
  constructor(
    public row: number,
    public name: string,
    private g: number,
    private sub: number,
    private tagBits: number,
    private flags: number,
    public hue: number,
    public shape: number,
  ) {}
  get id() { return idForRow(this.row); }
  get handle() { return `${PACKS[FLAT[this.g].pack].slug}/${this.name}`; }
  get kind() { return FLAT[this.g].kind; }
  get media() { return FLAT[this.g].media; }
  get pack() { return PACKS[FLAT[this.g].pack].slug; }
  get subpack() { return this.sub ? PACKS[FLAT[this.g].pack].subpacks[this.sub - 1] : null; }
  get category() { return this.categoryOverride ?? FLAT[this.g].category; }
  set category(v: string) { this.categoryOverride = v; }
  get tags(): string[] {
    if (this.tagsOverride) return this.tagsOverride;
    const g = FLAT[this.g];
    const out: string[] = [];
    for (let k = 0; k < g.tags.length; k++) if (this.tagBits % 256 & (1 << k)) out.push(g.tags[k]);
    const adj = Math.floor(this.tagBits / 256);
    out.push(ADJ[adj] === "mini" ? "small" : ADJ[adj]);
    return out;
  }
  set tags(v: string[]) { this.tagsOverride = v; }
  get formats() { return FLAT[this.g].formats; }
  get paths() { const g = FLAT[this.g]; const d = g.dirs[this.sub]; return g.formats.map((f) => `${d}/${this.name}.${f}`); }
  get rigged() { return !!(this.flags & RIGGED); }
  get animated() { return !!(this.flags & ANIMATED); }
  get tile() { return FLAT[this.g].tile ?? null; }
  get active() { return !!(this.flags & ACTIVE); }
  set active(v: boolean) { this.flags = v ? this.flags | ACTIVE : this.flags & ~ACTIVE; }
  get facets() { return PACK_FACETS[FLAT[this.g].pack]; }
  /** Group index (shared by every asset of one pack/kind/category): used by the search index. */
  get group() { return this.g; }
  get subIndex() { return this.sub; }
  get flagBits() { return this.flags; }
}

/** Per-group tables for the search index (pack slug, formats, directory per sub-pack index). */
export function groupTables(): { slug: string; pack: number; kind: string; category: string; tile: number | null; formats: string[]; dirs: string[] }[] {
  return FLAT.map((g) => ({ slug: PACKS[g.pack].slug, pack: g.pack, kind: g.kind, category: g.category, tile: g.tile ?? null, formats: g.formats, dirs: g.dirs }));
}

export const FLAG = { ACTIVE, RIGGED, ANIMATED };

export function groupOf(a: MockAsset): number | undefined {
  return a instanceof LazyAsset ? a.group : undefined;
}

export interface MockCatalog {
  assets: MockAsset[];
  packs: MockPack[];
  /** Row of an asset id, or undefined. */
  rowOf(id: string): number | undefined;
}

export function generateCatalog(count: number, seed = 7): MockCatalog {
  const rnd = mulberry32(seed);
  const totalWeight = PACKS.reduce((n, p) => n + p.weight, 0);
  const packs: MockPack[] = PACKS.map((p) => ({
    pack: p.slug, title: p.title, publisher: p.publisher, license: p.license, commitToRepo: p.commit, release: "1.0.0", assets: 0, available: true,
    kinds: [...new Set(p.groups.map((g) => g.kind))], subpacks: p.subpacks, theme: p.theme,
  }));
  const groupsOfPack: number[][] = PACKS.map(() => []);
  FLAT.forEach((g, gi) => groupsOfPack[g.pack].push(gi));
  const names: string[] = new Array(count);
  const gs = new Uint8Array(count);
  const subs = new Uint8Array(count);
  const bits = new Float64Array(count);
  const flags = new Uint8Array(count);
  const hues = new Uint16Array(count);
  const shapes = new Uint8Array(count);
  const used = new Set<string>();
  for (let i = 0; i < count; i++) {
    let w = (i * 7919) % totalWeight;
    let pi = 0;
    while (w >= PACKS[pi].weight) { w -= PACKS[pi].weight; pi++; }
    const p = PACKS[pi];
    const gi = groupsOfPack[pi][Math.floor(rnd() * groupsOfPack[pi].length)];
    const g = FLAT[gi];
    const noun = g.nouns[Math.floor(rnd() * g.nouns.length)];
    const n = Math.floor(i / 11);
    const adjI = n % ADJ.length;
    const variant = String.fromCharCode(97 + (Math.floor(n / ADJ.length) % 26));
    const serial = Math.floor(n / (ADJ.length * 26));
    const base = g.media === "audio" || g.kind === "sheet" ? `${noun}_${variant}` : `${noun}_${ADJ[adjI]}_${variant}`;
    let name = serial > 0 ? `${base}_${String(serial + 1).padStart(2, "0")}` : base;
    for (let dup = 2; used.has(p.slug + "/" + name); dup++) name = `${base}_${String(serial + dup).padStart(2, "0")}`;
    used.add(p.slug + "/" + name);
    let mask = 1;
    for (let k = 1; k < g.tags.length; k++) if (rnd() < 0.7) mask |= 1 << k;
    names[i] = name;
    gs[i] = gi;
    subs[i] = p.subpacks.length ? 1 + Math.floor(rnd() * p.subpacks.length) : 0;
    bits[i] = mask + adjI * 256;
    flags[i] = (g.rigged ? RIGGED : 0) | (g.animated || (g.media === "model" && rnd() < 0.04) ? ANIMATED : 0) | (rnd() > 0.01 ? ACTIVE : 0);
    shapes[i] = SHAPE[noun] ?? Math.floor(rnd() * 6);
    hues[i] = Math.floor(rnd() * 360);
  }
  used.clear();
  // The mock's "path order" (rows = positions in it) sorts by name so the first screen mixes kinds.
  const order = Array.from({ length: count }, (_, i) => i).sort((a, b) => (names[a] < names[b] ? -1 : names[a] > names[b] ? 1 : FLAT[gs[a]].pack - FLAT[gs[b]].pack));
  const assets: MockAsset[] = new Array(count);
  order.forEach((i, row) => {
    assets[row] = new LazyAsset(row, names[i], gs[i], subs[i], bits[i], flags[i], hues[i], shapes[i]);
    packs[FLAT[gs[i]].pack].assets++;
  });
  return { assets, packs: packs.filter((p) => p.assets > 0), rowOf: (id) => { const r = rowOfId(id); return r !== undefined && r < count ? r : undefined; } };
}
