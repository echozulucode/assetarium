// Format loaders (S3 viewer.js, typed). GLB/glTF first, FBX and OBJ as fallbacks. A `LoadingManager`
// per load records companion files that failed, so a missing texture is reported, not silent.
import * as THREE from "three";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MTLLoader } from "three/addons/loaders/MTLLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";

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

export const parseModel: Parser = async (format, url) => {
  const manager = new THREE.LoadingManager();
  const failed: string[] = [];
  manager.onError = (u) => failed.push(u);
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
