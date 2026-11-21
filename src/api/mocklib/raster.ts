// Mock rasterizations for the `raster` viewer and for the gallery thumbnails of the format samples
// (WP-72U). The real backend renders SVG/SWF/DXF/TMX/TSX/MAT to PNG (contract v5 §19.25.3); the mock
// draws original procedural pictures of the same kind and encodes them as PNG. The UI only ever
// sees these PNGs (never SVG or other source bytes), exactly as with the `thumb` protocol. WP-76U:
// SWF frames (the `?f=` frame renders of §19.26.5) move the picture per frame, and a `.blend`
// shows its embedded 128×68 `TEST` thumbnail scaled up (§19.26.3).
import { encodePng } from "../../viewers/fixtures/png";
import type { MockMaterial } from "./formats";

export type RasterExt = "svg" | "swf" | "dxf" | "tmx" | "tsx" | "mat" | "blend";
export const RASTER_EXTS: readonly RasterExt[] = ["svg", "swf", "dxf", "tmx", "tsx", "mat", "blend"];
export const isRasterExt = (e: string): e is RasterExt => (RASTER_EXTS as readonly string[]).includes(e);

export interface RasterSpec {
  ext: RasterExt;
  hue: number;
  /** Which picture of the kind (0, 1, 2…). */
  variant: number;
  /** Intrinsic size (absent for DXF and MAT: the render's aspect is used). */
  width?: number;
  height?: number;
  /** MAT only: the material the sphere is shaded with. */
  material?: MockMaterial;
  /** SWF only: the 1-based frame drawn (default 1, the thumbnail). */
  frame?: number;
}

type RGBA = [number, number, number, number];
const CLEAR: RGBA = [0, 0, 0, 0];

function hsl(h: number, s: number, l: number): [number, number, number] {
  const k = (n: number) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
  return [Math.round(f(0) * 255), Math.round(f(8) * 255), Math.round(f(4) * 255)];
}
const rgba = (c: [number, number, number], a = 255): RGBA => [c[0], c[1], c[2], a];
const hash = (x: number, y: number, s: number) => {
  let h = (x * 374761393 + y * 668265263 + s * 2147483647) | 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
};

/** Aspect (w/h) of the render. */
export function rasterAspect(s: RasterSpec): number {
  if (s.width && s.height) return s.width / s.height;
  return s.ext === "dxf" ? 4 / 3 : 1;
}

/** Output size: the longest side is `maxSide` (contract v5 §19.25.3). */
export function rasterSize(s: RasterSpec, maxSide: number): { w: number; h: number } {
  const a = rasterAspect(s);
  return a >= 1 ? { w: maxSide, h: Math.max(1, Math.round(maxSide / a)) } : { w: Math.max(1, Math.round(maxSide * a)), h: maxSide };
}

// ---- per-format shaders: (u, v) in [0,1]² → colour -------------------------------------------------

function inPolygon(x: number, y: number, pts: [number, number][]): boolean {
  let inside = false;
  for (let i = 0, j = pts.length - 1; i < pts.length; j = i++) {
    const [xi, yi] = pts[i];
    const [xj, yj] = pts[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
}

function star(cx: number, cy: number, r0: number, r1: number, n = 5): [number, number][] {
  return Array.from({ length: n * 2 }, (_, i) => {
    const a = -Math.PI / 2 + (i * Math.PI) / n;
    const r = i % 2 ? r0 : r1;
    return [cx + Math.cos(a) * r, cy + Math.sin(a) * r] as [number, number];
  });
}

function svgShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const fill = rgba(hsl(s.hue, 0.62, 0.52));
  const rim = rgba(hsl(s.hue, 0.55, 0.3));
  const light = rgba(hsl((s.hue + 40) % 360, 0.85, 0.82));
  const starPts = star(0.5, 0.48, 0.12, 0.27);
  const triPts: [number, number][] = [[0.5, 0.24], [0.74, 0.68], [0.26, 0.68]];
  const shield = (u: number, v: number, k: number) => {
    const x = (u - 0.5) / k + 0.5;
    const y = (v - 0.5) / k + 0.5;
    if (y < 0.08 || y > 0.94) return false;
    const half = y < 0.55 ? 0.4 : 0.4 * Math.sqrt(Math.max(0, 1 - ((y - 0.55) / 0.39) ** 2));
    return Math.abs(x - 0.5) < half;
  };
  return (u, v) => {
    const d = Math.hypot(u - 0.5, v - 0.5);
    if (s.variant % 3 === 0) {
      if (!shield(u, v, 1)) return CLEAR;
      if (!shield(u, v, 0.86)) return rim;
      return inPolygon(u, v, starPts) ? light : fill;
    }
    if (s.variant % 3 === 1) {
      if (d > 0.46) return CLEAR;
      if (d > 0.4) return rim;
      return inPolygon(u, v, starPts) ? light : fill;
    }
    if (d > 0.46) return CLEAR;
    if (d < 0.3) return inPolygon(u, v, triPts) ? light : CLEAR;
    return d > 0.43 || d < 0.33 ? rim : fill;
  };
}

/** The SWF banner sample (variant 2, 468×60): stripes scroll and a ball bounces along it. */
function bannerShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const f = (s.frame ?? 1) - 1;
  const a = hsl(s.hue, 0.55, 0.42);
  const b = hsl(s.hue, 0.55, 0.36);
  const ball = hsl((s.hue + 180) % 360, 0.75, 0.6);
  const aspect = (s.width ?? 468) / (s.height ?? 60);
  const bx = 0.04 + 0.92 * (0.5 - 0.5 * Math.cos((f / 300) * Math.PI * 2));
  const by = 0.3 + 0.45 * Math.abs(Math.sin((f / 30) * Math.PI));
  return (u, v) => {
    const d = Math.hypot((u - bx) * aspect, v - (1 - by));
    if (d < 0.17) return d > 0.14 ? [30, 30, 40, 255] : rgba(ball);
    const stripe = Math.floor((u * aspect + v - f * 0.02) * 4) % 2 === 0;
    return rgba(stripe ? a : b);
  };
}

function swfShader(s: RasterSpec): (u: number, v: number) => RGBA {
  if (s.variant === 2) return bannerShader(s);
  // Frame k of the 48-frame scene: the character walks to the right and back; the sun sinks.
  const f = (s.frame ?? 1) - 1;
  const walk = 0.5 - 0.5 * Math.cos((f / 48) * Math.PI * 2);
  const cx = walk * 0.4;
  const hop = Math.abs(Math.sin((f / 6) * Math.PI)) * 0.03;
  const sunY = 0.24 + 0.18 * (f / 48);
  const skyTop = hsl((s.hue + 200) % 360, 0.6, 0.45);
  const skyBot = hsl((s.hue + 190) % 360, 0.55, 0.78);
  const ground = hsl(110, 0.4, 0.38);
  const groundDark = hsl(110, 0.42, 0.3);
  const body = hsl(s.hue, 0.6, 0.55);
  return (u, v) => {
    const sun = Math.hypot((u - 0.78) * 1.375, v - sunY);
    if (sun < 0.11) {
      const t = sun / 0.11;
      const c = [255, Math.round(236 - 60 * t), Math.round(140 - 100 * t)];
      return [c[0], c[1], c[2], 255];
    }
    // the "sprite": a box character standing on the ground
    const x = u - cx;
    const y = v + hop;
    if (x > 0.1 && x < 0.22 && y > 0.52 && y < 0.75) {
      if (y > 0.58 && y < 0.62 && ((x > 0.13 && x < 0.15) || (x > 0.17 && x < 0.19))) return [20, 20, 30, 255];
      return rgba(body);
    }
    if (v > 0.75 + 0.03 * Math.sin(u * 12)) return rgba((Math.floor(u * 22) + Math.floor(v * 30)) % 2 ? ground : groundDark);
    const t = v / 0.78;
    return [Math.round(skyTop[0] + (skyBot[0] - skyTop[0]) * t), Math.round(skyTop[1] + (skyBot[1] - skyTop[1]) * t), Math.round(skyTop[2] + (skyBot[2] - skyTop[2]) * t), 255];
  };
}

const TERRAIN = {
  meadow: { base: [hsl(105, 0.45, 0.42), hsl(100, 0.45, 0.47)], water: hsl(205, 0.6, 0.48), path: hsl(40, 0.45, 0.62), tree: hsl(130, 0.45, 0.25) },
  cave: { base: [hsl(30, 0.12, 0.26), hsl(30, 0.1, 0.3)], water: hsl(195, 0.5, 0.32), path: hsl(35, 0.2, 0.45), tree: hsl(280, 0.35, 0.55) },
};

/** A tile of the generated terrain at map tile (tx, ty), pixel (lx, ly) in a 16-px tile. */
function tilePixel(kind: "meadow" | "cave", tx: number, ty: number, lx: number, ly: number, seed: number): RGBA {
  const t = TERRAIN[kind];
  const n = hash(Math.floor(tx / 3), Math.floor(ty / 3), seed);
  const r = hash(tx, ty, seed + 1);
  const edge = lx === 0 || ly === 0;
  if (n < 0.18) return rgba(edge ? [t.water[0] - 12, t.water[1] - 12, t.water[2] - 12] : t.water);
  if ((tx + seed) % 9 === 4 || (ty + seed) % 7 === 3) return rgba(t.path);
  if (r > 0.82) {
    const d = Math.hypot(lx - 7.5, ly - 7.5);
    if (d < 6) return rgba(t.tree);
  }
  return rgba(t.base[((lx >> 2) + (ly >> 2) + (r > 0.5 ? 1 : 0)) % 2]);
}

function tmxShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const W = s.width ?? 480;
  const H = s.height ?? 320;
  const kind = s.variant % 2 ? "cave" : "meadow";
  return (u, v) => {
    const px = Math.min(W - 1, Math.floor(u * W));
    const py = Math.min(H - 1, Math.floor(v * H));
    return tilePixel(kind, px >> 4, py >> 4, px & 15, py & 15, s.variant + 3);
  };
}

function tsxShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const W = s.width ?? 128;
  const H = s.height ?? 96;
  const kind = s.variant % 2 ? "cave" : "meadow";
  return (u, v) => {
    const px = Math.min(W - 1, Math.floor(u * W));
    const py = Math.min(H - 1, Math.floor(v * H));
    const tx = px >> 4;
    const ty = py >> 4;
    if ((px & 15) === 15 || (py & 15) === 15) return [0, 0, 0, 60];
    return tilePixel(kind, tx * 3 + ty, ty * 5, px & 15, py & 15, 9);
  };
}

/** `.blend` embedded thumbnail (the `TEST` block, here 128×68): a viewport-grey render of a few
 *  shaded blocks, drawn at its own resolution and scaled up nearest, as `image2d::fit` upscales. */
function blendShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const W = s.width ?? 128;
  const H = s.height ?? 68;
  const cols = [hsl(s.hue, 0.5, 0.5), hsl((s.hue + 120) % 360, 0.45, 0.5), hsl((s.hue + 240) % 360, 0.4, 0.55)];
  return (u, v) => {
    const px = Math.min(W - 1, Math.floor(u * W));
    const py = Math.min(H - 1, Math.floor(v * H));
    // three figures standing on a floor
    for (let k = 0; k < 3; k++) {
      const x0 = 20 + k * 36;
      const head = Math.hypot(px - (x0 + 8), py - 18) < 6;
      const body = px >= x0 + 2 && px < x0 + 15 && py >= 24 && py < 50;
      if (head || body) {
        const lit = px < x0 + 8 ? 1.12 : 0.82;
        const c = cols[k];
        return [Math.min(255, Math.round(c[0] * lit)), Math.min(255, Math.round(c[1] * lit)), Math.min(255, Math.round(c[2] * lit)), 255];
      }
    }
    if (py >= 50) return [72 - (py - 50), 72 - (py - 50), 76 - (py - 50), 255];
    const g = 58 + Math.round((py / H) * 20);
    return [g, g, g + 2, 255];
  };
}

/** DXF: line art drawn on a transparent background (dark lines, ACI colours for details). */
function dxfDraw(px: Uint8Array, w: number, h: number, s: RasterSpec): void {
  const scale = Math.min(w / 40, h / 30);
  const ox = (w - 40 * scale) / 2;
  const oy = (h - 30 * scale) / 2;
  const P = (x: number, y: number): [number, number] => [ox + x * scale, oy + (30 - y) * scale]; // Y flipped
  const thick = Math.max(1, Math.round(w / 700));
  const plot = (x: number, y: number, c: [number, number, number]) => {
    for (let dy = 0; dy < thick; dy++)
      for (let dx = 0; dx < thick; dx++) {
        const X = Math.round(x) + dx;
        const Y = Math.round(y) + dy;
        if (X < 0 || Y < 0 || X >= w || Y >= h) continue;
        px.set([c[0], c[1], c[2], 255], (Y * w + X) * 4);
      }
  };
  const line = (a: [number, number], b: [number, number], c: [number, number, number]) => {
    const [x0, y0] = P(...a);
    const [x1, y1] = P(...b);
    const n = Math.ceil(Math.hypot(x1 - x0, y1 - y0) * 2) + 1;
    for (let i = 0; i <= n; i++) plot(x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n, c);
  };
  const arc = (cx: number, cy: number, r: number, a0: number, a1: number, c: [number, number, number]) => {
    const steps = 64;
    let prev: [number, number] = [cx + r * Math.cos(a0), cy + r * Math.sin(a0)];
    for (let i = 1; i <= steps; i++) {
      const a = a0 + ((a1 - a0) * i) / steps;
      const next: [number, number] = [cx + r * Math.cos(a), cy + r * Math.sin(a)];
      line(prev, next, c);
      prev = next;
    }
  };
  const ink: [number, number, number] = [0x20, 0x20, 0x20];
  const red: [number, number, number] = [255, 0, 0];
  const blue: [number, number, number] = [0, 0, 255];
  const green: [number, number, number] = [0, 160, 0];
  const rect = (x0: number, y0: number, x1: number, y1: number, c: [number, number, number]) => {
    line([x0, y0], [x1, y0], c);
    line([x1, y0], [x1, y1], c);
    line([x1, y1], [x0, y1], c);
    line([x0, y1], [x0, y0], c);
  };
  if (s.variant % 2 === 0) {
    // floor plan: outer walls, rooms, doors as arcs, a round table
    rect(2, 2, 38, 28, ink);
    rect(3, 3, 37, 27, ink);
    line([18, 3], [18, 15], ink);
    line([3, 15], [14, 15], ink);
    line([22, 15], [37, 15], ink);
    arc(14, 15, 4, 0, Math.PI / 2, red);
    arc(18, 19, 3, Math.PI, Math.PI * 1.5, red);
    arc(28, 8, 3, 0, Math.PI * 2, blue);
    for (let i = 0; i < 4; i++) rect(24 + i * 3, 20, 26 + i * 3, 24, green);
  } else {
    // bracket drawing: outline, holes, centre lines
    rect(6, 6, 34, 12, ink);
    rect(6, 12, 12, 26, ink);
    arc(9, 22, 1.5, 0, Math.PI * 2, blue);
    arc(28, 9, 1.5, 0, Math.PI * 2, blue);
    arc(18, 9, 1.5, 0, Math.PI * 2, blue);
    line([4, 9], [36, 9], red);
    line([9, 4], [9, 28], red);
    arc(12, 12, 3, 0, Math.PI / 2, green);
  }
}

/** Unity MAT preview (§19.25.3): a lit sphere, Blinn-Phong with the material's colour, gloss,
 *  metallic and emission; the main texture only when it resolves (a brick pattern here). */
function matShader(s: RasterSpec): (u: number, v: number) => RGBA {
  const m = s.material;
  const col = (name: string, def: number[]) => {
    const c = m?.colors.find((x) => x.name === name);
    return c ? [c.r, c.g, c.b] : def;
  };
  const fl = (name: string, def: number) => m?.floats.find((x) => x.name === name)?.value ?? def;
  const color = col("_Color", [0.8, 0.8, 0.8]);
  const emission = m?.keywords.includes("_EMISSION") || col("_EmissionColor", [0, 0, 0]).some((c) => c > 0) ? col("_EmissionColor", [0, 0, 0]) : [0, 0, 0];
  const gloss = fl("_Glossiness", 0.5);
  const metal = fl("_Metallic", 0);
  const main = m?.textures.find((t) => t.name === "_MainTex");
  const textured = !!main?.found;
  const [sx, sy] = main?.scale ?? [1, 1];
  const [ox, oy] = main?.offset ?? [0, 0];
  const L = [-0.5, 0.7, 0.5];
  const ll = Math.hypot(L[0], L[1], L[2]);
  const Ln = L.map((x) => x / ll);
  const Hv = [Ln[0], Ln[1], Ln[2] + 1];
  const hl = Math.hypot(Hv[0], Hv[1], Hv[2]);
  const Hn = Hv.map((x) => x / hl);
  const power = 2 ** (1 + 10 * gloss);
  return (u, v) => {
    const nx = u * 2 - 1;
    const ny = -(v * 2 - 1);
    const r2 = nx * nx + ny * ny;
    if (r2 > 0.92 * 0.92) return CLEAR;
    const k = 1 / 0.92;
    const x = nx * k;
    const y = ny * k;
    const z = Math.sqrt(Math.max(0, 1 - x * x - y * y));
    let albedo = color;
    if (textured) {
      const tu = (0.5 + Math.atan2(x, z) / (2 * Math.PI)) * sx + ox;
      const tv = (0.5 - Math.asin(y) / Math.PI) * sy + oy;
      const row = Math.floor(tv * 8);
      const brickU = tu * 4 + (row % 2) * 0.5;
      const mortar = tv * 8 - row < 0.1 || brickU - Math.floor(brickU) < 0.05;
      const t = mortar ? [0.78, 0.76, 0.72] : [0.72 + 0.1 * hash(Math.floor(brickU), row, 3), 0.36, 0.28];
      albedo = [albedo[0] * t[0], albedo[1] * t[1], albedo[2] * t[2]];
    }
    const diff = Math.max(0, x * Ln[0] + y * Ln[1] + z * Ln[2]);
    const spec = Math.pow(Math.max(0, x * Hn[0] + y * Hn[1] + z * Hn[2]), power) * (0.25 + 0.75 * gloss);
    const out = [0, 1, 2].map((i) => {
      const tint = 1 + (albedo[i] - 1) * metal;
      return albedo[i] * (0.25 + diff * (1 - metal)) + albedo[i] * metal * 0.6 * diff + tint * spec + emission[i] * 0.6;
    });
    return [Math.min(255, Math.round(out[0] * 255)), Math.min(255, Math.round(out[1] * 255)), Math.min(255, Math.round(out[2] * 255)), 255];
  };
}

/** RGBA pixels of a rasterization whose longest side is `maxSide`. */
export function renderRaster(s: RasterSpec, maxSide: number): { w: number; h: number; px: Uint8Array } {
  const { w, h } = rasterSize(s, maxSide);
  const px = new Uint8Array(w * h * 4);
  if (s.ext === "dxf") {
    dxfDraw(px, w, h, s);
    return { w, h, px };
  }
  const shader =
    s.ext === "svg" ? svgShader(s) : s.ext === "swf" ? swfShader(s) : s.ext === "tmx" ? tmxShader(s) : s.ext === "tsx" ? tsxShader(s) : s.ext === "blend" ? blendShader(s) : matShader(s);
  // 2×2 supersampling for the smooth shapes up to 1024 px (not for SWF frames, which are drawn on
  // demand during playback); tiles and the blend thumbnail are drawn nearest.
  const ss = (s.ext === "svg" || s.ext === "mat" || (s.ext === "swf" && s.frame === undefined)) && maxSide <= 1024 ? 2 : 1;
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let j = 0; j < ss; j++)
        for (let i = 0; i < ss; i++) {
          const c = shader((x + (i + 0.5) / ss) / w, (y + (j + 0.5) / ss) / h);
          r += c[0] * c[3];
          g += c[1] * c[3];
          b += c[2] * c[3];
          a += c[3];
        }
      const o = (y * w + x) * 4;
      if (a > 0) {
        px[o] = Math.round(r / a);
        px[o + 1] = Math.round(g / a);
        px[o + 2] = Math.round(b / a);
        px[o + 3] = Math.round(a / (ss * ss));
      }
    }
  return { w, h, px };
}

export function rasterPng(s: RasterSpec, maxSide: number): { png: Uint8Array; w: number; h: number } {
  const r = renderRaster(s, maxSide);
  return { png: encodePng(r.w, r.h, r.px), w: r.w, h: r.h };
}
