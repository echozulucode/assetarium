import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { describe, expect, it } from "vitest";
import type { ClipSource, PackFile } from "../../api/types";
import { buildGlb } from "../fixtures/glb";
import { bindClip, buildClipChoices, findClip, unboundTracks } from "./clips";

const pf = (rel: string): PackFile => ({ rel, packPath: `p/${rel}`, size: 1 });
const src = (name: string, clips: string[]): ClipSource => ({ assetId: `ast_${name}`, name, format: "glb", main: pf(`${name}.glb`), files: [pf(`${name}.glb`)], clips, relation: "exact", missingOnModel: [] });

async function parse(bytes: Uint8Array) {
  const ab = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  return new GLTFLoader().parseAsync(ab, "");
}

describe("clip picker", () => {
  it("lists the model's own clips, then each compatible source's clips", () => {
    const choices = buildClipChoices(["Sway"], [src("Rig_Medium_General", ["Idle_A", "Walk"]), src("Rig_Medium_Move", ["Run"])]);
    expect(choices.map((c) => [c.origin, c.clip, c.sourceName])).toEqual([
      ["own", "Sway", null],
      ["shared", "Idle_A", "Rig_Medium_General"],
      ["shared", "Walk", "Rig_Medium_General"],
      ["shared", "Run", "Rig_Medium_Move"],
    ]);
    expect(new Set(choices.map((c) => c.key)).size).toBe(choices.length);
  });
  it("lists nothing for a model with no clips and no compatible files", () => {
    expect(buildClipChoices([], [])).toEqual([]);
  });
  it("finds clips by exact or armature-prefixed name", () => {
    const a = new THREE.AnimationClip("Rig|Walk", 1, []);
    expect(findClip([a], "Walk")).toBe(a);
    expect(findClip([a], "Run")).toBeUndefined();
  });
});

describe("binding a clip from another file to a skeleton", () => {
  it("reports 0 unbound tracks for a compatible rig, with the model's own clip and a shared one", async () => {
    const model = await parse(buildGlb({ clips: ["Sway"], texture: false }));
    const clipFile = await parse(buildGlb({ mesh: false, clips: ["Wave"] }));
    expect(model.animations.map((a) => a.name)).toEqual(["Sway"]);
    const wave = findClip(clipFile.animations, "Wave")!;
    expect(wave.tracks.length).toBe(2);
    const shared = bindClip(model.scene, wave);
    expect(shared.report.unbound).toEqual([]);
    expect(shared.report.tracks).toBe(2);
    const own = bindClip(model.scene, model.animations[0], shared.mixer);
    expect(own.report.unbound).toEqual([]);
  });
  it("reports tracks that target bones the model does not have", async () => {
    const model = await parse(buildGlb({ clips: ["Sway"], texture: false }));
    const bad = new THREE.AnimationClip("Bad", 1, [new THREE.QuaternionKeyframeTrack("Tail.quaternion", [0, 1], [0, 0, 0, 1, 0, 0, 0, 1])]);
    expect(unboundTracks(model.scene, bad)).toEqual(["Tail.quaternion"]);
  });
  it("actually moves the skeleton between two times", async () => {
    const model = await parse(buildGlb({ clips: ["Sway"], texture: false }));
    const { mixer } = bindClip(model.scene, model.animations[0]);
    const spine = model.scene.getObjectByName("Spine")!;
    mixer.setTime(0);
    model.scene.updateMatrixWorld(true);
    const a = spine.matrixWorld.elements.slice();
    mixer.setTime(0.5);
    model.scene.updateMatrixWorld(true);
    const b = spine.matrixWorld.elements.slice();
    expect(Math.max(...a.map((v, i) => Math.abs(v - b[i])))).toBeGreaterThan(0.1);
  });
});
