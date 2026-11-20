// Clip picking and binding. The backend pairs clip files with a model by rig relation
// (`compatible_clips`: exact, or compatible when one skeleton has extra joints; contract v5
// §19.24.2); the viewer never computes signatures or relations, it only loads what it is given.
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
  /** "own" clips and exact-rig sources: "exact". */
  relation: "exact" | "compatible";
  /** Joints the clip's rig has and this model lacks (their tracks are dropped). Untrusted names. */
  missingOnModel: string[];
}

/** How many missing joint names an option label spells out. */
export const MISSING_NAMES_MAX = 4;

/** "missing on model: handslot.l, handslot.r" (at most MISSING_NAMES_MAX names, then "+N more"). */
export function missingOnModelText(missing: readonly string[]): string {
  const names = missing.slice(0, MISSING_NAMES_MAX).map((n) => (n.length > 48 ? `${n.slice(0, 47)}…` : n));
  const more = missing.length - names.length;
  return `missing on model: ${names.join(", ")}${more > 0 ? ` +${more} more` : ""}`;
}

/** The option text: compatible clips say which joints the model lacks. */
export function clipOptionLabel(c: ClipChoice): string {
  if (c.origin === "own") return c.label;
  const base = `${c.label} (${c.sourceName})`;
  return c.relation === "compatible" && c.missingOnModel.length > 0 ? `${base} — ${missingOnModelText(c.missingOnModel)}` : base;
}

/** The picker's list: the model's own clips first, then the sources' clips, exact rigs before
 *  compatible ones (each keeps the backend's order). */
export function buildClipChoices(own: string[], compatible: ClipSource[]): ClipChoice[] {
  const out: ClipChoice[] = own.map((clip) => ({ key: `own:${clip}`, label: clip, origin: "own", sourceIndex: null, sourceName: null, clip, relation: "exact", missingOnModel: [] }));
  for (const rel of ["exact", "compatible"] as const) {
    compatible.forEach((src, i) => {
      if ((src.relation ?? "exact") !== rel) return;
      const missing = rel === "compatible" ? (src.missingOnModel ?? []) : [];
      for (const clip of src.clips) out.push({ key: `src:${i}:${clip}`, label: clip, origin: "shared", sourceIndex: i, sourceName: src.name, clip, relation: rel, missingOnModel: missing });
    });
  }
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
