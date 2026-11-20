// The `unitymat` analysis facts (contract v5 §19.25.2) read defensively for the MAT property table.
// Facts come from a file in a pack: every name and value is untrusted data. Unknown shapes give an
// empty table, never an exception; numbers that are not finite are kept out of swatches.
import type { AssetAnalysis, RepAnalysis } from "../../api/types";

export interface UnityColor {
  name: string;
  r: number;
  g: number;
  b: number;
  a: number;
}

export interface UnityFloat {
  name: string;
  value: number;
}

export interface UnityTexture {
  name: string;
  guid?: string;
  fileID?: number;
  found: boolean;
  scale: [number, number];
  offset: [number, number];
}

/** The facts shape the `unitymat` analyzer writes. */
export interface UnityMatFacts {
  name: string;
  shader: { fileID?: number; guid?: string } | null;
  keywords: string[];
  colors: UnityColor[];
  floats: UnityFloat[];
  textures: UnityTexture[];
  truncated: boolean;
}

const isRecord = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
const num = (v: unknown): number => (typeof v === "number" ? v : typeof v === "string" && v.trim() !== "" ? Number(v) : NaN);
const pair = (v: unknown, def: number): [number, number] => (Array.isArray(v) && v.length >= 2 ? [num(v[0]), num(v[1])] : [def, def]);
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v.slice(0, 512) : []);

/** The analysis row of the asset's MAT file, if any. */
export function unityMatRep(analysis: AssetAnalysis | null | undefined): RepAnalysis | null {
  return analysis?.reps.find((r) => r.analyzer === "unitymat") ?? analysis?.reps.find((r) => r.format.toLowerCase() === "mat") ?? null;
}

/** The facts of a `unitymat` row: the cache row is an envelope `{facts, index}` (real backend);
 *  the mock gives the facts directly. Null when the shape is not a material's. */
export function readUnityMat(raw: unknown): UnityMatFacts | null {
  const f = isRecord(raw) && isRecord(raw.facts) ? raw.facts : raw;
  if (!isRecord(f)) return null;
  if (!("colors" in f) && !("floats" in f) && !("textures" in f) && !("shader" in f)) return null;
  const shader = isRecord(f.shader) ? { fileID: Number.isFinite(num(f.shader.fileID)) ? num(f.shader.fileID) : undefined, guid: str(f.shader.guid) || undefined } : null;
  return {
    name: str(f.name),
    shader,
    keywords: list(f.keywords).map(str).filter(Boolean),
    colors: list(f.colors)
      .filter(isRecord)
      .map((c) => ({ name: str(c.name), r: num(c.r), g: num(c.g), b: num(c.b), a: c.a === undefined ? 1 : num(c.a) })),
    floats: list(f.floats)
      .filter(isRecord)
      .map((x) => ({ name: str(x.name), value: num(x.value) })),
    textures: list(f.textures)
      .filter(isRecord)
      .map((t) => ({
        name: str(t.name),
        guid: str(t.guid) || undefined,
        fileID: Number.isFinite(num(t.fileID)) ? num(t.fileID) : undefined,
        found: t.found === true,
        scale: pair(t.scale, 1),
        offset: pair(t.offset, 0),
      })),
    truncated: f.truncated === true,
  };
}

/** CSS colour of a swatch: channels clamped to 0..1 (HDR colours show at full brightness), alpha
 *  kept; null when a channel is not a finite number. */
export function swatchCss(c: Pick<UnityColor, "r" | "g" | "b" | "a">): string | null {
  const ch = [c.r, c.g, c.b, c.a];
  if (!ch.every((x) => Number.isFinite(x))) return null;
  const to255 = (x: number) => Math.round(Math.min(1, Math.max(0, x)) * 255);
  return `rgba(${to255(c.r)}, ${to255(c.g)}, ${to255(c.b)}, ${Math.min(1, Math.max(0, c.a)).toFixed(3)})`;
}

/** A number for the table: up to 3 decimals, "?" when not finite. */
export function numText(x: number): string {
  if (!Number.isFinite(x)) return "?";
  return String(+x.toFixed(3));
}

/** True when any channel is above 1 (an HDR colour, e.g. emission). */
export function isHdr(c: UnityColor): boolean {
  return [c.r, c.g, c.b].some((x) => Number.isFinite(x) && x > 1);
}
