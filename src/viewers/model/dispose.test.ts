// 50 load/dispose cycles with a stub parser (no WebGL, no renderer): every geometry, material and
// texture the "loader" creates must be disposed when the next asset replaces it or the viewer closes.
import * as THREE from "three";
import { describe, expect, it } from "vitest";
import { ModelSession, SupersededError } from "./session";
import type { Parser } from "./parsers";

function counters() {
  const c = { created: { geometry: 0, texture: 0, material: 0 }, disposed: { geometry: 0, texture: 0, material: 0 } };
  const track = <T extends THREE.EventDispatcher<{ dispose: object }>>(o: T, k: keyof typeof c.created): T => {
    c.created[k]++;
    (o as unknown as THREE.EventDispatcher).addEventListener("dispose" as never, (() => c.disposed[k]++) as never);
    return o;
  };
  const parser: Parser = async () => {
    const root = new THREE.Group();
    for (let i = 0; i < 3; i++) {
      const geo = track(new THREE.BoxGeometry(1, 1, 1) as never, "geometry") as THREE.BufferGeometry;
      const tex = track(new THREE.DataTexture(new Uint8Array([255, 0, 0, 255]), 1, 1) as never, "texture") as THREE.Texture;
      const mat = track(new THREE.MeshStandardMaterial({ map: tex }) as never, "material") as THREE.Material;
      root.add(new THREE.Mesh(geo, mat));
    }
    return { root, animations: [new THREE.AnimationClip("Idle", 1, [])], failed: [] };
  };
  return { c, parser };
}

describe("ModelSession disposal", () => {
  it("disposes geometries, materials and textures across 50 load/dispose cycles", async () => {
    const { c, parser } = counters();
    const s = new ModelSession(parser);
    for (let i = 0; i < 50; i++) {
      await s.load(`pack://x/${i}.glb`, "glb");
      expect(s.model).not.toBeNull();
      s.dispose();
      expect(s.model).toBeNull();
    }
    expect(c.created.geometry).toBe(150);
    expect(c.disposed).toEqual(c.created);
  });

  it("disposes the previous asset when another one loads, and the last one on close", async () => {
    const { c, parser } = counters();
    const s = new ModelSession(parser);
    for (let i = 0; i < 50; i++) await s.load("u", "glb");
    expect(c.disposed.geometry).toBe(49 * 3);
    s.dispose();
    expect(c.disposed).toEqual(c.created);
  });

  it("detaches from the scene and disposes a clip scene when it is replaced", async () => {
    const { c, parser } = counters();
    const scene = new THREE.Scene();
    const s = new ModelSession(parser, (r) => scene.add(r), (r) => scene.remove(r));
    await s.load("u", "glb");
    expect(scene.children).toHaveLength(1);
    await s.playShared("u2", "glb", "Idle");
    await s.playShared("u3", "glb", "Idle");
    s.dispose();
    expect(scene.children).toHaveLength(0);
    expect(c.disposed).toEqual(c.created);
  });

  it("disposes a load that was superseded while its parser was running", async () => {
    const { c, parser } = counters();
    let release: () => void = () => {};
    const gate = new Promise<void>((r) => (release = r));
    const slow: Parser = async (f, u) => {
      const res = await parser(f, u);
      await gate;
      return res;
    };
    const s = new ModelSession(slow);
    const first = s.load("a", "glb");
    s.dispose(); // viewer switched away
    release();
    await expect(first).rejects.toBeInstanceOf(SupersededError);
    expect(c.disposed).toEqual(c.created);
  });
});
