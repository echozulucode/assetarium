// Format loaders (S3 viewer.js, typed). GLB/glTF first, FBX and OBJ as fallbacks. A `LoadingManager`
// per load records companion files that failed, so a missing texture is reported, not silent.
import * as THREE from "three";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MTLLoader } from "three/addons/loaders/MTLLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { packBase } from "../urls";

export interface ParseResult {
  root: THREE.Object3D;
  animations: THREE.AnimationClip[];
  /** Companion URLs (textures, buffers, materials) that failed to load. */
  failed: string[];
}

export type Parser = (format: string, url: string) => Promise<ParseResult>;

/** Bound on an OBJ text we will scan for `mtllib`. */
const MAX_OBJ_BYTES = 256 * 1024 * 1024;

function forceDoubleSide(root: THREE.Object3D): void {
  root.traverse((o) => {
    const m = (o as THREE.Mesh).material;
    for (const mat of Array.isArray(m) ? m : m ? [m] : []) mat.side = THREE.DoubleSide;
  });
}

/** What a refused URL is replaced with: a blob URL that was never created, so every loader fails it
 *  at once without touching the network. */
export const BLOCKED_URL = "blob:null/assetarium-blocked";

/** Loaders may fetch only from the pack protocol, `blob:` and `data:` (WP-65 L9): a model file
 *  names its companions, and those names are data, so a URI to another origin is refused even
 *  where no CSP applies (the dev server and the bridge). */
export function allowedUrl(url: string, base: string): boolean {
  if (url.startsWith("data:") || url.startsWith("blob:")) return url !== BLOCKED_URL;
  if (!base || base.startsWith("data:") || base.startsWith("blob:")) return false;
  try {
    return new URL(url, base).href.startsWith(base);
  } catch {
    return false;
  }
}

/** A `LoadingManager` that refuses URLs outside `base`; each refused URL is listed in `failed`. */
export function guardedManager(base: string, failed: string[]): THREE.LoadingManager {
  const manager = new THREE.LoadingManager();
  manager.setURLModifier((u) => {
    if (allowedUrl(u, base)) return u;
    failed.push(u);
    return BLOCKED_URL;
  });
  manager.onError = (u) => {
    if (u !== BLOCKED_URL) failed.push(u);
  };
  return manager;
}

export const parseModel: Parser = async (format, url) => {
  const failed: string[] = [];
  const manager = guardedManager(packBase(), failed);
  const f = format.toLowerCase();
  if (f === "glb" || f === "gltf") {
    const g = await new GLTFLoader(manager).loadAsync(url);
    return { root: g.scene, animations: g.animations, failed };
  }
  if (f === "fbx") {
    const root = await new FBXLoader(manager).loadAsync(url);
    forceDoubleSide(root); // FBX exports from the packs have back-faces culled wrongly (S3)
    return { root, animations: root.animations, failed };
  }
  if (f === "obj") {
    const text = (await new THREE.FileLoader(manager).loadAsync(url)) as string;
    if (text.length > MAX_OBJ_BYTES) throw new Error("OBJ file is too large to preview");
    const loader = new OBJLoader(manager);
    const m = /^\s*mtllib\s+(.+?)\s*$/m.exec(text);
    if (m) {
      // The name comes from the file: it is data. It is resolved relative to the OBJ's own URL only.
      const mtlUrl = new URL(m[1].split("/").map(encodeURIComponent).join("/"), url).href;
      try {
        const mats = await new MTLLoader(manager).loadAsync(mtlUrl);
        mats.preload();
        loader.setMaterials(mats);
      } catch {
        failed.push(mtlUrl);
      }
    }
    const root = loader.parse(text);
    forceDoubleSide(root);
    return { root, animations: [], failed };
  }
  throw new Error(`No 3D loader for format "${format}"`);
};
