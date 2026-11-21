// Generated STL and 3DS bytes for the mock backend and the viewer tests (WP-72U). Shapes are
// simple procedural solids (a gear-shaped bracket, a stepped plinth, a textured crate); nothing
// is copied from a pack.
import { encodePng } from "../../viewers/fixtures/png";

type V3 = [number, number, number];
type Tri = [V3, V3, V3];

/** Box centred at (cx, cy, cz) with sizes (sx, sy, sz); 12 outward-facing triangles. */
function boxTris(cx: number, cy: number, cz: number, sx: number, sy: number, sz: number): Tri[] {
  const x0 = cx - sx / 2, x1 = cx + sx / 2, y0 = cy - sy / 2, y1 = cy + sy / 2, z0 = cz - sz / 2, z1 = cz + sz / 2;
  const q = (a: V3, b: V3, c: V3, d: V3): Tri[] => [[a, b, c], [a, c, d]];
  return [
    ...q([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]), // +z
    ...q([x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]), // -z
    ...q([x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]), // +x
    ...q([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]), // -x
    ...q([x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]), // +y
    ...q([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]), // -y
  ];
}

/** A star-shaped outline (gear) in XZ extruded along Y; fans from the centre. */
function gearTris(teeth: number, r0: number, r1: number, h: number): Tri[] {
  const pts: [number, number][] = [];
  for (let i = 0; i < teeth * 4; i++) {
    const a = (i / (teeth * 4)) * Math.PI * 2;
    const r = i % 4 < 2 ? r1 : r0;
    pts.push([Math.cos(a) * r, Math.sin(a) * r]);
  }
  const out: Tri[] = [];
  const n = pts.length;
  for (let i = 0; i < n; i++) {
    const [ax, az] = pts[i];
    const [bx, bz] = pts[(i + 1) % n];
    out.push([[0, h, 0], [bx, h, bz], [ax, h, az]]); // top (+y)
    out.push([[0, 0, 0], [ax, 0, az], [bx, 0, bz]]); // bottom (-y)
    out.push([[ax, 0, az], [ax, h, az], [bx, h, bz]]); // side
    out.push([[ax, 0, az], [bx, h, bz], [bx, 0, bz]]);
  }
  return out;
}

export type StlShape = "gear" | "plinth";

export function stlTriangles(shape: StlShape): Tri[] {
  if (shape === "gear") return [...gearTris(12, 0.8, 1, 0.3), ...boxTris(0, 0.55, 0, 0.5, 0.5, 0.5)];
  return [...boxTris(0, 0.15, 0, 2, 0.3, 2), ...boxTris(0, 0.45, 0, 1.5, 0.3, 1.5), ...boxTris(0, 0.75, 0, 1, 0.3, 1), ...boxTris(0, 1.3, 0, 0.4, 0.8, 0.4)];
}

function normal([a, b, c]: Tri): V3 {
  const u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
  const v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
  const n: V3 = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
  const l = Math.hypot(...n) || 1;
  return [n[0] / l, n[1] / l, n[2] / l];
}

/** Binary STL: 80-byte header, u32 count, 50 bytes per triangle (size = 84 + 50·n exactly). */
export function buildStlBinary(shape: StlShape): Uint8Array {
  const tris = stlTriangles(shape);
  const buf = new ArrayBuffer(84 + 50 * tris.length);
  const dv = new DataView(buf);
  const header = `assetarium mock stl ${shape}`;
  for (let i = 0; i < header.length; i++) dv.setUint8(i, header.charCodeAt(i));
  dv.setUint32(80, tris.length, true);
  tris.forEach((t, i) => {
    let o = 84 + i * 50;
    for (const v of [normal(t), ...t]) for (const c of v) (dv.setFloat32(o, c, true), (o += 4));
    dv.setUint16(o, 0, true);
  });
  return new Uint8Array(buf);
}

/** ASCII STL of the same shape. */
export function buildStlAscii(shape: StlShape): string {
  const f = (n: number) => n.toExponential(6);
  const lines = [`solid ${shape}`];
  for (const t of stlTriangles(shape)) {
    lines.push(`  facet normal ${normal(t).map(f).join(" ")}`, "    outer loop");
    for (const v of t) lines.push(`      vertex ${v.map(f).join(" ")}`);
    lines.push("    endloop", "  endfacet");
  }
  lines.push(`endsolid ${shape}`);
  return lines.join("\n") + "\n";
}

// ---- 3DS -------------------------------------------------------------------------------------------

const enc = new TextEncoder();
const cstr = (s: string) => {
  const b = enc.encode(s);
  const o = new Uint8Array(b.length + 1);
  o.set(b);
  return o;
};

function chunk(id: number, ...parts: Uint8Array[]): Uint8Array {
  const len = 6 + parts.reduce((n, p) => n + p.length, 0);
  const out = new Uint8Array(len);
  const dv = new DataView(out.buffer);
  dv.setUint16(0, id, true);
  dv.setUint32(2, len, true);
  let o = 6;
  for (const p of parts) (out.set(p, o), (o += p.length));
  return out;
}

const u16 = (...v: number[]) => {
  const b = new Uint8Array(v.length * 2);
  const dv = new DataView(b.buffer);
  v.forEach((x, i) => dv.setUint16(i * 2, x, true));
  return b;
};
const u32 = (v: number) => {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, v, true);
  return b;
};
const f32 = (v: number[]) => {
  const b = new Uint8Array(v.length * 4);
  const dv = new DataView(b.buffer);
  v.forEach((x, i) => dv.setFloat32(i * 4, x, true));
  return b;
};

export interface TdsOptions {
  /** Texture names written in the material's MAT_TEXMAP / MAT_BUMPMAP (data, as a file would hold). */
  diffuseMap?: string;
  bumpMap?: string;
  /** Box size. */
  size?: [number, number, number];
}

/** A textured box as a 3DS file: one material (diffuse colour + texture map), one mesh with
 *  per-face vertices (24), UVs and a material group. */
export function build3ds(opts: TdsOptions = {}): Uint8Array {
  const [sx, sy, sz] = opts.size ?? [1.2, 1, 1];
  const pos: number[] = [];
  const uv: number[] = [];
  const faces: number[] = [];
  const tris = boxTris(0, sy / 2, 0, sx, sy, sz);
  for (let i = 0; i < tris.length; i += 2) {
    // two triangles per face, [a,b,c] and [a,c,d]: one quad with its own four vertices
    const quad: V3[] = [tris[i][0], tris[i][1], tris[i][2], tris[i + 1][2]];
    const base = pos.length / 3;
    for (const v of quad) pos.push(...v);
    uv.push(0, 0, 1, 0, 1, 1, 0, 1);
    faces.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }
  const nFaces = faces.length / 3;
  const faceData: number[] = [];
  for (let i = 0; i < nFaces; i++) faceData.push(faces[i * 3], faces[i * 3 + 1], faces[i * 3 + 2], 7);
  const matName = "crate_mat";
  const mapChunk = (id: number, name: string) => chunk(id, chunk(0x0030, u16(100)), chunk(0xa300, cstr(name)));
  const material = chunk(
    0xafff,
    chunk(0xa000, cstr(matName)),
    chunk(0xa020, chunk(0x0011, new Uint8Array([200, 150, 90]))),
    ...(opts.diffuseMap !== undefined ? [mapChunk(0xa200, opts.diffuseMap)] : []),
    ...(opts.bumpMap !== undefined ? [mapChunk(0xa230, opts.bumpMap)] : []),
  );
  const mesh = chunk(
    0x4000,
    cstr("crate"),
    chunk(
      0x4100,
      chunk(0x4110, u16(pos.length / 3), f32(pos)),
      chunk(0x4120, u16(nFaces), u16(...faceData), chunk(0x4130, cstr(matName), u16(nFaces), u16(...Array.from({ length: nFaces }, (_, i) => i)))),
      chunk(0x4140, u16(uv.length / 2), f32(uv)),
    ),
  );
  return chunk(0x4d4d, chunk(0x0002, u32(3)), chunk(0x3d3d, chunk(0x3d3e, u32(3)), material, mesh));
}

/** A 64x64 crate texture: planks with a darker frame. */
export function crateTexturePng(): Uint8Array {
  const S = 64;
  const px = new Uint8Array(S * S * 4);
  for (let y = 0; y < S; y++)
    for (let x = 0; x < S; x++) {
      const frame = x < 6 || y < 6 || x >= S - 6 || y >= S - 6 || Math.abs(x - y) < 4;
      const seam = y % 16 === 0;
      const c = frame ? [120, 76, 40] : seam ? [150, 100, 55] : [196, 142, 82];
      px.set([c[0], c[1], c[2], 255], (y * S + x) * 4);
    }
  return encodePng(S, S, px);
}

/** WP-76U: a textured crate as OBJ text with `mtllib`, plus its MTL, whose `map_Kd` names the
 *  texture by an 8.3 short name (as old exporters wrote it; contract v5 §19.25.8 item 1, §19.26.8).
 *  Faces carry UVs so the texture shows. */
export function buildObjCrate(mtlName: string): string {
  const v: V3[] = [];
  const lines = ["# generated crate (Assetarium mock)", `mtllib ${mtlName}`, "o crate"];
  const s = 0.5;
  const corners: V3[] = [[-s, 0, s], [s, 0, s], [s, 2 * s, s], [-s, 2 * s, s], [-s, 0, -s], [s, 0, -s], [s, 2 * s, -s], [-s, 2 * s, -s]];
  for (const c of corners) v.push(c);
  for (const c of v) lines.push(`v ${c[0]} ${c[1]} ${c[2]}`);
  lines.push("vt 0 0", "vt 1 0", "vt 1 1", "vt 0 1");
  lines.push("usemtl crate_wood");
  // quads (1-based), counter-clockwise from outside
  const quads = [[1, 2, 3, 4], [6, 5, 8, 7], [2, 6, 7, 3], [5, 1, 4, 8], [4, 3, 7, 8], [5, 6, 2, 1]];
  for (const q of quads) lines.push(`f ${q.map((i, k) => `${i}/${k + 1}`).join(" ")}`);
  return lines.join("\n") + "\n";
}

export function buildObjCrateMtl(textureName: string): string {
  return ["# generated material (Assetarium mock)", "newmtl crate_wood", "Ka 1 1 1", "Kd 1 1 1", "Ks 0 0 0", "d 1", "illum 1", `map_Kd ${textureName}`, ""].join("\n");
}
