// Mock rig relation (WP-71U, contract v5 §19.24.2): a stand-in for asset_catalog::rig so the UI
// shows realistic RigSummary / RigMatch / ClipSource data in a plain browser. Two generic humanoid
// skeletons model the KayKit case from the brief: a 23-joint animation rig ("Rig_Medium", with the
// hand slots) and a 21-joint model rig without `handslot.l` / `handslot.r`. The joint names are
// generic bone names, not data from any pack. This is mock backend code; the UI never computes
// a relation.
import type { RigMatch, RigSummary } from "../types";
import type { MockAsset } from "./generate";

export interface MockRig {
  signature: string;
  /** Normalized joint names, sorted. */
  joints: string[];
}

const SIDE = (j: string[]) => [...j.map((n) => `${n}.l`), ...j.map((n) => `${n}.r`)];
const CORE = ["hips", "spine", "chest", "neck", "head"];
const ARM = ["upperarm", "lowerarm", "wrist", "hand"];
const LEG = ["upperleg", "lowerleg", "foot", "toes"];

/** 23 joints: the animation rig (the brief's `rig:aa3d…`). */
export const RIG_FULL: MockRig = { signature: "rig:aa3d41f07c2e9b15", joints: [...CORE, ...SIDE(ARM), ...SIDE(["handslot"]), ...SIDE(LEG)].sort() };
/** 21 joints: the model rig without the hand slots (the brief's `Mannequin_Medium`). */
export const RIG_MEDIUM: MockRig = { signature: "rig:5c1e07b2d94a6f38", joints: [...CORE, ...SIDE(ARM), ...SIDE(LEG)].sort() };

/** Rigged mock assets (townsfolk-lite) carry the full rig, except a few "farmer" models (variants
 *  a and b: five assets in the 400- and 3000-asset catalogs) that carry the medium one, so that,
 *  as in KayKit, the medium model has few exact matches and many compatible ones. */
export function mockRigOf(a: MockAsset): MockRig | null {
  if (!a.rigged) return null;
  const [noun, , variant] = a.name.split("_");
  return noun === "farmer" && (variant === "a" || variant === "b") ? RIG_MEDIUM : RIG_FULL;
}

export interface Relation {
  relation: "exact" | "compatible";
  missingHere: string[];
  missingThere: string[];
}

/** §19.24.2: exact on equal signatures; compatible when one joint set is a strict subset of the
 *  other and the smaller has at least max(2, ⌈larger / 2⌉) joints; otherwise none. */
export function mockRelation(a: MockRig, b: MockRig): Relation | null {
  if (a.signature === b.signature) return { relation: "exact", missingHere: [], missingThere: [] };
  const A = new Set(a.joints);
  const B = new Set(b.joints);
  const missingHere = b.joints.filter((j) => !A.has(j)).sort();
  const missingThere = a.joints.filter((j) => !B.has(j)).sort();
  const subset = (missingHere.length === 0) !== (missingThere.length === 0);
  const small = Math.min(A.size, B.size);
  const large = Math.max(A.size, B.size);
  if (!subset || small < Math.max(2, Math.ceil(large / 2))) return null;
  return { relation: "compatible", missingHere, missingThere };
}

interface Counts {
  assets: number;
  animations: number;
}

const tables = new WeakMap<MockAsset[], Map<string, Counts>>();

/** Active assets and animations per signature (cached per catalog array). */
function countsOf(assets: MockAsset[]): Map<string, Counts> {
  let t = tables.get(assets);
  if (t) return t;
  t = new Map();
  for (const a of assets) {
    if (!a.active) continue;
    const r = mockRigOf(a);
    if (!r) continue;
    const c = t.get(r.signature) ?? { assets: 0, animations: 0 };
    c.assets++;
    if (a.kind === "animation") c.animations++;
    t.set(r.signature, c);
  }
  tables.set(assets, t);
  return t;
}

const ALL = [RIG_FULL, RIG_MEDIUM];

export function mockRigMatch(a: MockAsset, other: MockRig, assets: MockAsset[]): RigMatch | null {
  const mine = mockRigOf(a);
  if (!mine) return null;
  const rel = mockRelation(mine, other);
  if (!rel) return null;
  const c = countsOf(assets).get(other.signature) ?? { assets: 0, animations: 0 };
  const self = a.active && other.signature === mine.signature;
  return {
    signature: other.signature,
    relation: rel.relation,
    joints: other.joints.length,
    assets: c.assets - (self ? 1 : 0),
    animations: c.animations - (self && a.kind === "animation" ? 1 : 0),
    missingHere: rel.missingHere,
    missingThere: rel.missingThere,
  };
}

/** `AssetDetail.rig` for a mock asset: exact first, then compatible by missing count, then animations. */
export function mockRigSummary(a: MockAsset, assets: MockAsset[]): RigSummary | undefined {
  const mine = mockRigOf(a);
  if (!mine) return undefined;
  const matches = ALL.map((r) => mockRigMatch(a, r, assets))
    .filter((m): m is RigMatch => !!m && (m.relation === "compatible" || m.assets > 0))
    .sort((x, y) => (x.relation === y.relation ? x.missingHere.length + x.missingThere.length - (y.missingHere.length + y.missingThere.length) || y.animations - x.animations || (x.signature < y.signature ? -1 : 1) : x.relation === "exact" ? -1 : 1));
  return { signature: mine.signature, joints: mine.joints.length, complete: true, matches, matchesTruncated: false };
}

/** `RelatedAsset.why` for mode rig (§19.24.2). */
export function rigWhy(m: RigMatch): string {
  if (m.relation === "exact") return "rig exact";
  const names = (l: string[]) => (l.length > 8 ? `${l.slice(0, 8).join(", ")}, …` : l.join(", "));
  return m.missingHere.length ? `rig compatible: missing here ${names(m.missingHere)}` : `rig compatible: missing there ${names(m.missingThere)}`;
}
