// The renderer-free half of the 3D viewer: owns the loaded model, its clip scene and the mixer,
// and disposes everything when the asset changes. The renderer wrapper (engine.ts) sits on top, so
// the load/dispose cycle is testable without WebGL by injecting a parser.
import * as THREE from "three";
import { bindClip, findClip, type BindReport } from "./clips";
import { disposeObject } from "./dispose";
import { parseModel, type Parser } from "./parsers";

export interface ModelInfo {
  triangles: number;
  joints: number;
  ownClips: string[];
  size: [number, number, number];
  center: [number, number, number];
  radius: number;
  failed: string[];
}

export class SupersededError extends Error {
  constructor() {
    super("superseded");
  }
}

export function countTriangles(root: THREE.Object3D): number {
  let t = 0;
  root.traverse((o) => {
    const g = (o as THREE.Mesh).geometry as THREE.BufferGeometry | undefined;
    if (g?.attributes.position) t += (g.index ? g.index.count : g.attributes.position.count) / 3;
  });
  return Math.round(t);
}

export function countJoints(root: THREE.Object3D): number {
  const s = new Set<string>();
  root.traverse((o) => {
    if ((o as THREE.SkinnedMesh).isSkinnedMesh) (o as THREE.SkinnedMesh).skeleton.bones.forEach((b) => s.add(b.name));
    if ((o as THREE.Bone).isBone) s.add(o.name);
  });
  return s.size;
}

export class ModelSession {
  model: THREE.Object3D | null = null;
  ownClips: THREE.AnimationClip[] = [];
  mixer: THREE.AnimationMixer | null = null;
  action: THREE.AnimationAction | null = null;
  private clipScene: THREE.Object3D | null = null;
  private token = 0;

  constructor(
    private readonly parser: Parser = parseModel,
    private readonly onAttach: (root: THREE.Object3D) => void = () => {},
    private readonly onDetach: (root: THREE.Object3D) => void = () => {},
  ) {}

  async load(url: string, format: string): Promise<ModelInfo> {
    this.dispose();
    const mine = ++this.token;
    const res = await this.parser(format, url);
    if (mine !== this.token) {
      disposeObject(res.root);
      throw new SupersededError();
    }
    this.model = res.root;
    this.ownClips = res.animations;
    this.onAttach(res.root);
    const box = new THREE.Box3().setFromObject(res.root);
    const sph = box.getBoundingSphere(new THREE.Sphere());
    const size = box.getSize(new THREE.Vector3());
    return {
      triangles: countTriangles(res.root),
      joints: countJoints(res.root),
      ownClips: res.animations.map((a) => a.name),
      size: size.toArray() as [number, number, number],
      center: sph.center.toArray() as [number, number, number],
      radius: Math.max(sph.radius, 1e-6),
      failed: res.failed,
    };
  }

  /** Bind the model's own clip. */
  playOwn(name: string): BindReport | null {
    const clip = this.model ? findClip(this.ownClips, name) : undefined;
    return clip ? this.bind(clip) : null;
  }

  /** Load a compatible clip file (animations only; its scene is disposed straight away) and bind one clip. */
  async playShared(url: string, format: string, name: string): Promise<BindReport | null> {
    if (!this.model) return null;
    const mine = this.token;
    const res = await this.parser(format, url);
    if (mine !== this.token || !this.model) {
      disposeObject(res.root);
      throw new SupersededError();
    }
    if (this.clipScene) disposeObject(this.clipScene);
    this.clipScene = res.root; // kept only until the next change; it owns no textures we show
    const clip = findClip(res.animations, name);
    return clip ? this.bind(clip) : null;
  }

  private bind(clip: THREE.AnimationClip): BindReport {
    const r = bindClip(this.model!, clip, this.mixer);
    this.mixer = r.mixer;
    this.action = r.action;
    return r.report;
  }

  stopClip(): void {
    if (this.mixer && this.model) {
      this.mixer.stopAllAction();
      this.mixer.uncacheRoot(this.model);
    }
    this.mixer = null;
    this.action = null;
  }

  setWireframe(on: boolean): void {
    this.model?.traverse((o) => {
      const m = (o as THREE.Mesh).material;
      for (const mat of Array.isArray(m) ? m : m ? [m] : []) (mat as THREE.MeshStandardMaterial).wireframe = on;
    });
  }

  dispose(): void {
    this.token++;
    this.stopClip();
    if (this.model) {
      this.onDetach(this.model);
      disposeObject(this.model);
      this.model = null;
    }
    if (this.clipScene) {
      disposeObject(this.clipScene);
      this.clipScene = null;
    }
    this.ownClips = [];
  }
}
