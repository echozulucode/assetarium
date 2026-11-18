// Clip picking and binding. The backend pairs clip files with a model by rig signature
// (`compatible_clips`); the viewer never computes signatures, it only loads what it is given.
import * as THREE from "three";
import type { ClipSource } from "../../api/types";

export interface ClipChoice {
  key: string;
  label: string;
  /** "own": a clip inside the model file. "shared": from a compatible clip file (index into the sources). */
  origin: "own" | "shared";
  sourceIndex: number | null;
  sourceName: string | null;
  clip: string;
}

/** The picker's list: the model's own clips first, then each compatible source's clips. */
export function buildClipChoices(own: string[], compatible: ClipSource[]): ClipChoice[] {
  const out: ClipChoice[] = own.map((clip) => ({ key: `own:${clip}`, label: clip, origin: "own", sourceIndex: null, sourceName: null, clip }));
  compatible.forEach((src, i) => {
    for (const clip of src.clips) out.push({ key: `src:${i}:${clip}`, label: clip, origin: "shared", sourceIndex: i, sourceName: src.name, clip });
  });
  return out;
}

/** Exact name first; then the glTF habit of prefixing with the armature (`Rig|Walk`). */
export function findClip(list: readonly THREE.AnimationClip[], name: string): THREE.AnimationClip | undefined {
  return list.find((a) => a.name === name) ?? list.find((a) => a.name.endsWith("|" + name) || a.name.endsWith(name));
}

export interface BindReport {
  clip: string;
  duration: number;
  tracks: number;
  /** Track names whose node is not in the model. 0 for a compatible rig. */
  unbound: string[];
}

export function unboundTracks(model: THREE.Object3D, clip: THREE.AnimationClip): string[] {
  return clip.tracks.filter((t) => !THREE.PropertyBinding.findNode(model, THREE.PropertyBinding.parseTrackName(t.name).nodeName)).map((t) => t.name);
}

export function bindClip(model: THREE.Object3D, clip: THREE.AnimationClip, previous?: THREE.AnimationMixer | null): { mixer: THREE.AnimationMixer; action: THREE.AnimationAction; report: BindReport } {
  if (previous) {
    previous.stopAllAction();
    previous.uncacheRoot(model);
  }
  const mixer = new THREE.AnimationMixer(model);
  const action = mixer.clipAction(clip);
  action.play();
  mixer.setTime(0);
  model.updateMatrixWorld(true);
  return { mixer, action, report: { clip: clip.name, duration: clip.duration, tracks: clip.tracks.length, unbound: unboundTracks(model, clip) } };
}
