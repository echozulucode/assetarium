// A generated skinned test model: a two-joint "pillar" (Hip -> Spine) with a checker texture and one
// clip, plus a clip-only file on the same skeleton (what `compatible_clips` returns for a rig).
import { concat, encodePng } from "./png";

export interface GlbOptions {
  mesh?: boolean;
  texture?: boolean;
  /** Clip names; each is the same two-joint sway at a different amplitude. */
  clips: string[];
}

const quatY = (a: number) => [0, Math.sin(a / 2), 0, Math.cos(a / 2)];
const quatZ = (a: number) => [0, 0, Math.sin(a / 2), Math.cos(a / 2)];

function pillarGeometry() {
  const pos: number[] = [];
  const nor: number[] = [];
  const uv: number[] = [];
  const joints: number[] = [];
  const weights: number[] = [];
  const idx: number[] = [];
  const hx = 0.3;
  const H = 1.6;
  // face: normal, u axis, v axis (all unit), origin handled by the centre offset.
  const faces: [number[], number[], number[]][] = [
    [[0, 0, 1], [1, 0, 0], [0, 1, 0]],
    [[0, 0, -1], [-1, 0, 0], [0, 1, 0]],
    [[1, 0, 0], [0, 0, -1], [0, 1, 0]],
    [[-1, 0, 0], [0, 0, 1], [0, 1, 0]],
    [[0, 1, 0], [1, 0, 0], [0, 0, -1]],
    [[0, -1, 0], [1, 0, 0], [0, 0, 1]],
  ];
  for (const [n, u, v] of faces) {
    const base = pos.length / 3;
    const side = n[1] === 0;
    const rows = side ? 3 : 2;
    for (let j = 0; j < rows; j++) {
      for (let i = 0; i < 2; i++) {
        const su = i * 2 - 1;
        const sv = side ? j - 1 : j * 2 - 1;
        const x = n[0] * hx + u[0] * su * hx + (side ? 0 : v[0] * sv * hx);
        const z = n[2] * hx + u[2] * su * hx + (side ? 0 : v[2] * sv * hx);
        const y = side ? H / 2 + sv * (H / 2) : n[1] > 0 ? H : 0;
        pos.push(x, y, z);
        nor.push(...n);
        uv.push((su + 1) / 2, (sv + 1) / 2);
        const w1 = Math.min(1, Math.max(0, (y - 0.4) / 0.8));
        joints.push(0, 1, 0, 0);
        weights.push(1 - w1, w1, 0, 0);
      }
    }
    for (let j = 0; j < rows - 1; j++) {
      const a = base + j * 2;
      idx.push(a, a + 1, a + 2, a + 1, a + 3, a + 2);
    }
  }
  return { pos, nor, uv, joints, weights, idx };
}

function checkerPng(): Uint8Array {
  const S = 16;
  const px = new Uint8Array(S * S * 4);
  for (let y = 0; y < S; y++)
    for (let x = 0; x < S; x++) {
      const on = ((x >> 2) + (y >> 2)) % 2 === 0;
      px.set(on ? [230, 160, 70, 255] : [70, 110, 200, 255], (y * S + x) * 4);
    }
  return encodePng(S, S, px);
}

export function buildGlb(opts: GlbOptions): Uint8Array {
  const mesh = opts.mesh ?? true;
  const texture = (opts.texture ?? true) && mesh;
  const bufs: Uint8Array[] = [];
  const views: object[] = [];
  const accessors: object[] = [];
  const pad4 = (b: Uint8Array) => {
    if (b.length % 4 === 0) return b;
    const o = new Uint8Array(Math.ceil(b.length / 4) * 4);
    o.set(b);
    return o;
  };
  let offset = 0;
  const addView = (bytes: Uint8Array, target?: number): number => {
    const b = pad4(bytes);
    views.push({ buffer: 0, byteOffset: offset, byteLength: bytes.length, ...(target ? { target } : {}) });
    bufs.push(b);
    offset += b.length;
    return views.length - 1;
  };
  const f32 = (a: number[]) => new Uint8Array(new Float32Array(a).buffer);
  const addAcc = (bytes: Uint8Array, componentType: number, count: number, type: string, extra: object = {}, target?: number) => {
    accessors.push({ bufferView: addView(bytes, target), componentType, count, type, ...extra });
    return accessors.length - 1;
  };

  const attrs: Record<string, number> = {};
  let indices = -1;
  const g = pillarGeometry();
  if (mesh) {
    const xs = g.pos.filter((_, i) => i % 3 === 0);
    const ys = g.pos.filter((_, i) => i % 3 === 1);
    const zs = g.pos.filter((_, i) => i % 3 === 2);
    attrs.POSITION = addAcc(f32(g.pos), 5126, g.pos.length / 3, "VEC3", { min: [Math.min(...xs), Math.min(...ys), Math.min(...zs)], max: [Math.max(...xs), Math.max(...ys), Math.max(...zs)] }, 34962);
    attrs.NORMAL = addAcc(f32(g.nor), 5126, g.nor.length / 3, "VEC3", {}, 34962);
    if (texture) attrs.TEXCOORD_0 = addAcc(f32(g.uv), 5126, g.uv.length / 2, "VEC2", {}, 34962);
    attrs.JOINTS_0 = addAcc(new Uint8Array(g.joints), 5121, g.joints.length / 4, "VEC4", {}, 34962);
    attrs.WEIGHTS_0 = addAcc(f32(g.weights), 5126, g.weights.length / 4, "VEC4", {}, 34962);
    indices = addAcc(new Uint8Array(new Uint16Array(g.idx).buffer), 5123, g.idx.length, "SCALAR", {}, 34963);
  }
  let ibm = -1;
  if (mesh) ibm = addAcc(f32([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -0.8, 0, 1]), 5126, 2, "MAT4");

  const times = addAcc(f32([0, 0.5, 1]), 5126, 3, "SCALAR", { min: [0], max: [1] });
  const animations = opts.clips.map((name, n) => {
    const k = 1 + n * 0.35;
    const hipRot = addAcc(f32([...quatY(0), ...quatY(0.9 * k), ...quatY(0)]), 5126, 3, "VEC4");
    const spineRot = addAcc(f32([...quatZ(0), ...quatZ(0.7 * k), ...quatZ(0)]), 5126, 3, "VEC4");
    return {
      name,
      samplers: [{ input: times, output: hipRot, interpolation: "LINEAR" }, { input: times, output: spineRot, interpolation: "LINEAR" }],
      channels: [
        { sampler: 0, target: { node: mesh ? 1 : 0, path: "rotation" } },
        { sampler: 1, target: { node: mesh ? 2 : 1, path: "rotation" } },
      ],
    };
  });

  const json: Record<string, unknown> = {
    asset: { version: "2.0", generator: "assetarium-wp63-fixture" },
    scene: 0,
    scenes: [{ nodes: mesh ? [0, 1] : [0] }],
    nodes: mesh
      ? [{ name: "Pillar", mesh: 0, skin: 0 }, { name: "Hip", children: [2] }, { name: "Spine", translation: [0, 0.8, 0] }]
      : [{ name: "Hip", children: [1] }, { name: "Spine", translation: [0, 0.8, 0] }],
    animations,
  };
  if (mesh) {
    json.skins = [{ joints: [1, 2], skeleton: 1, inverseBindMatrices: ibm }];
    json.materials = [{ name: "pillar", pbrMetallicRoughness: { baseColorFactor: [1, 1, 1, 1], metallicFactor: 0, roughnessFactor: 0.8, ...(texture ? { baseColorTexture: { index: 0 } } : {}) } }];
    json.meshes = [{ name: "Pillar", primitives: [{ attributes: attrs, indices, material: 0 }] }];
    if (texture) {
      const img = addView(checkerPng());
      json.images = [{ bufferView: img, mimeType: "image/png" }];
      json.samplers = [{ magFilter: 9728, minFilter: 9728 }];
      json.textures = [{ source: 0, sampler: 0 }];
    }
  }
  const bin = concat(bufs);
  json.bufferViews = views;
  json.accessors = accessors;
  json.buffers = [{ byteLength: bin.length }];

  let jsonBytes = new TextEncoder().encode(JSON.stringify(json));
  if (jsonBytes.length % 4) {
    const p = new Uint8Array(Math.ceil(jsonBytes.length / 4) * 4).fill(0x20);
    p.set(jsonBytes);
    jsonBytes = p;
  }
  const total = 12 + 8 + jsonBytes.length + 8 + bin.length;
  const out = new Uint8Array(total);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, 0x46546c67, true);
  dv.setUint32(4, 2, true);
  dv.setUint32(8, total, true);
  dv.setUint32(12, jsonBytes.length, true);
  dv.setUint32(16, 0x4e4f534a, true);
  out.set(jsonBytes, 20);
  const o = 20 + jsonBytes.length;
  dv.setUint32(o, bin.length, true);
  dv.setUint32(o + 4, 0x004e4942, true);
  out.set(bin, o + 8);
  return out;
}

/** The same model as a `.gltf` whose one buffer is a base64 `data:` URI: the form the desktop
 *  app's CSP must allow in `connect-src` (WP-65 M2 self-test). */
export function glbToEmbeddedGltf(glb: Uint8Array): string {
  const dv = new DataView(glb.buffer, glb.byteOffset, glb.byteLength);
  const jsonLen = dv.getUint32(12, true);
  const json = JSON.parse(new TextDecoder().decode(glb.subarray(20, 20 + jsonLen))) as Record<string, unknown>;
  const o = 20 + jsonLen;
  const bin = glb.subarray(o + 8, o + 8 + dv.getUint32(o, true));
  let s = "";
  for (let i = 0; i < bin.length; i += 0x8000) s += String.fromCharCode(...bin.subarray(i, i + 0x8000));
  json.buffers = [{ byteLength: bin.length, uri: `data:application/octet-stream;base64,${btoa(s)}` }];
  return JSON.stringify(json);
}
