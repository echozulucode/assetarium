// WP-71U bridge fixture: synthetic pack folders for the bridge screenshots (no real asset files).
// The rigs follow crates/asset-catalog/tests/fixtures/wp71/rigs.rs (KayKit-like joint names, a
// skinned glTF with a data-URI buffer), plus a small cube on its own node so the viewer has
// something to draw (the rig signature depends on the skin's joint names only). Only glTF and text
// files: no format whose analyzer is still a stub (svg, swf, stl, 3ds, dxf, tmx, tsx, mat).
//
//   node docs/evidence/phase6/wp-71-72/ui/bridge-fixture.mjs <dir>
//
// Writes <dir>/Synthetic Rig Pack 1.0 (rigs + License.txt, CC0 wording), <dir>/Synthetic Props 1.0
// (cubes + License.txt, Kenney-style CC0 wording) and <dir>/Synthetic Mixed License 1.0 (two
// licence files that disagree).
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const out = process.argv[2];
if (!out) throw new Error("usage: bridge-fixture.mjs <dir>");

const MEDIUM = ["root", "hips", "spine", "chest", "upperarm.l", "lowerarm.l", "wrist.l", "hand.l", "upperarm.r", "lowerarm.r", "wrist.r", "hand.r", "head", "upperleg.l", "lowerleg.l", "foot.l", "toes.l", "upperleg.r", "lowerleg.r", "foot.r", "toes.r"];
const large = () => {
  const v = ["handslot.r", ...[...MEDIUM].reverse()];
  v.splice(5, 0, "handslot.l");
  return v;
};

const f32 = (a) => Buffer.from(new Float32Array(a).buffer);
const u16 = (a) => Buffer.from(new Uint16Array(a).buffer);

/** Unit cube (24 vertices, 12 triangles), offset by `y`. */
function cube(y, s) {
  const pos = [];
  const idx = [];
  const faces = [
    [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
    [[-1, 0, 0], [0, 1, 0], [0, 0, -1]],
    [[0, 1, 0], [0, 0, 1], [1, 0, 0]],
    [[0, -1, 0], [0, 0, -1], [1, 0, 0]],
    [[0, 0, 1], [1, 0, 0], [0, 1, 0]],
    [[0, 0, -1], [-1, 0, 0], [0, 1, 0]],
  ];
  for (const [n, u, v] of faces) {
    const b = pos.length / 3;
    for (const [a, c] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) {
      pos.push((n[0] + a * u[0] + c * v[0]) * s[0] / 2, (n[1] + a * u[1] + c * v[1]) * s[1] / 2 + y, (n[2] + a * u[2] + c * v[2]) * s[2] / 2);
    }
    idx.push(b, b + 1, b + 2, b, b + 2, b + 3);
  }
  return { pos, idx };
}

/** A glTF: one skin over named joint nodes, an optional clip moving the first joint, and a cube. */
function gltf({ joints = [], clip = null, size = [0.6, 1.6, 0.4] }) {
  const c = cube(size[1] / 2, size);
  const times = f32([0, 1]);
  const trans = f32([0, 0, 0, 0, 0.2, 0]);
  const pos = f32(c.pos);
  const idx = u16(c.idx);
  const bin = Buffer.concat([times, trans, pos, idx]);
  const off = [0, times.length, times.length + trans.length, times.length + trans.length + pos.length];
  const n = joints.length;
  const nodes = [...joints.map((j) => ({ name: j })), ...(n ? [{ name: "Body", skin: 0 }] : []), { name: "Display", mesh: 0 }];
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < c.pos.length; i += 3) for (let k = 0; k < 3; k++) (min[k] = Math.min(min[k], c.pos[i + k])), (max[k] = Math.max(max[k], c.pos[i + k]));
  const doc = {
    asset: { version: "2.0", generator: "assetarium wp-71u bridge fixture (synthetic)" },
    scene: 0,
    scenes: [{ nodes: nodes.map((_, i) => i) }],
    nodes,
    meshes: [{ name: "Display", primitives: [{ attributes: { POSITION: 2 }, indices: 3, material: 0 }] }],
    materials: [{ name: "Grey", pbrMetallicRoughness: { baseColorFactor: [0.55, 0.62, 0.72, 1], metallicFactor: 0, roughnessFactor: 0.8 } }],
    ...(n ? { skins: [{ joints: joints.map((_, i) => i) }] } : {}),
    buffers: [{ uri: `data:application/octet-stream;base64,${bin.toString("base64")}`, byteLength: bin.length }],
    bufferViews: [
      { buffer: 0, byteOffset: off[0], byteLength: times.length },
      { buffer: 0, byteOffset: off[1], byteLength: trans.length },
      { buffer: 0, byteOffset: off[2], byteLength: pos.length, target: 34962 },
      { buffer: 0, byteOffset: off[3], byteLength: idx.length, target: 34963 },
    ],
    accessors: [
      { bufferView: 0, componentType: 5126, count: 2, type: "SCALAR", min: [0], max: [1] },
      { bufferView: 1, componentType: 5126, count: 2, type: "VEC3" },
      { bufferView: 2, componentType: 5126, count: c.pos.length / 3, type: "VEC3", min, max },
      { bufferView: 3, componentType: 5123, count: c.idx.length, type: "SCALAR" },
    ],
    ...(clip && n ? { animations: [{ name: clip, channels: [{ sampler: 0, target: { node: 0, path: "translation" } }], samplers: [{ input: 0, output: 1 }] }] } : {}),
  };
  return JSON.stringify(doc);
}

function write(dir, files) {
  for (const [rel, body] of Object.entries(files)) {
    const p = path.join(out, dir, rel);
    mkdirSync(path.dirname(p), { recursive: true });
    writeFileSync(p, body);
  }
  console.log(path.join(out, dir));
}

// Sample wording written for this fixture (CC0 1.0 deed phrases), not copied from a pack.
const CC0 = "Synthetic Rig Pack (test fixture)\n\nCC0 1.0 Universal\n\nTo the extent possible under law, the authors have waived all copyright and related rights to this work.\nhttps://creativecommons.org/publicdomain/zero/1.0/\n";
const CC0_KENNEY_STYLE = "\n\tSynthetic Props (1.0)\n\n\tLicense: (Creative Commons Zero, CC0)\n\thttp://creativecommons.org/publicdomain/zero/1.0/\n\n\tFree to use in personal, educational and commercial projects.\n";
const CC_BY = "Textures in this folder: Creative Commons Attribution 4.0 International\nhttps://creativecommons.org/licenses/by/4.0/\n";

write("Synthetic Rig Pack 1.0", {
  "License.txt": CC0,
  "Characters/Mannequin_Medium.gltf": gltf({ joints: MEDIUM, size: [0.6, 1.6, 0.4] }),
  "Characters/Mannequin_Large.gltf": gltf({ joints: large(), size: [0.8, 2.0, 0.5] }),
  "Animations/Rig_Medium_General.gltf": gltf({ joints: large(), clip: "Idle", size: [0.3, 0.3, 0.3] }),
  "Animations/Rig_Medium_MovementBasic.gltf": gltf({ joints: large(), clip: "Walking_A", size: [0.3, 0.3, 0.3] }),
  "Characters/Root_Only.gltf": gltf({ joints: ["root"], size: [0.4, 0.4, 0.4] }),
  "Creatures/Snake.gltf": gltf({ joints: ["tail_1", "tail_2", "tail_3", "tail_4", "tail_5"], clip: "Slither", size: [1.4, 0.2, 0.2] }),
});
write("Synthetic Props 1.0", {
  "License.txt": CC0_KENNEY_STYLE,
  "Models/crate.gltf": gltf({ size: [1, 1, 1] }),
  "Models/pillar.gltf": gltf({ size: [0.5, 2, 0.5] }),
  "Models/plank.gltf": gltf({ size: [2, 0.1, 0.4] }),
});
write("Synthetic Mixed License 1.0", {
  "LICENSE-CC0.txt": CC0,
  "Textures/LICENSE-CC-BY.txt": CC_BY,
  "Models/crate.gltf": gltf({ size: [1, 1, 1] }),
});
