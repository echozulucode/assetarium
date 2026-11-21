// Format loaders (S3 viewer.js, typed). GLB/glTF first, FBX and OBJ as fallbacks; STL and 3DS
// (WP-72U, contract v5 §19.25.4). A `LoadingManager` per load records companion files that failed,
// so a missing texture is reported, not silent.
import * as THREE from "three";
import { FBXLoader } from "three/addons/loaders/FBXLoader.js";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MTLLoader } from "three/addons/loaders/MTLLoader.js";
import { OBJLoader } from "three/addons/loaders/OBJLoader.js";
import { STLLoader } from "three/addons/loaders/STLLoader.js";
import { TDSLoader } from "three/addons/loaders/TDSLoader.js";
import type { PackFile } from "../../api/types";
import { backend } from "../../app/backendRef";
import { packBase } from "../urls";

export interface ParseResult {
  root: THREE.Object3D;
  animations: THREE.AnimationClip[];
  /** Companion URLs (textures, buffers, materials) that failed to load. */
  failed: string[];
}

export interface ParseOptions {
  /** `viewer.files`: the only files a 3DS texture name may resolve to (§19.25.4); for OBJ, the
   *  entries with an `alias` map 8.3 names to the resolved files (§19.26.8). */
  files?: PackFile[];
  /** URL of a pack file (default: the active backend's `packUrl`). */
  packUrl?: (file: PackFile) => string;
  /** How long a 3DS or OBJ load waits for its textures before showing the model without them. */
  textureWaitMs?: number;
}

export type Parser = (format: string, url: string, opts?: ParseOptions) => Promise<ParseResult>;

/** Bound on an OBJ text we will scan for `mtllib`. */
const MAX_OBJ_BYTES = 256 * 1024 * 1024;
/** Bound on an STL or 3DS file we will parse (a binary STL with the analyzer's 6,666,666
 *  triangle cap is ~333 MB). */
const MAX_MESH_BYTES = 400 * 1024 * 1024;

/** What an unresolved 3DS texture loads instead: an empty (transparent) 1×1 PNG. */
export const EMPTY_TEXTURE_URL = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/** Lowercase last path segment of a texture name as a 3DS file writes it (`/` or `\\`). */
export function textureBasename(name: string): string {
  const seg = name.split(/[\\/]/).pop() ?? "";
  return seg.toLowerCase();
}

/** A requested texture name as a relative path for matching (`\\` read as `/`, lowercased, `./`
 *  dropped), or `null` when it is not one (absolute, a scheme or drive, or with `..`). */
export function textureRelPath(name: string): string | null {
  const p = name.trim().replace(/\\/g, "/").toLowerCase();
  if (!p || p.startsWith("/") || p.includes(":")) return null;
  const segs = p.split("/").filter((s) => s !== "" && s !== ".");
  if (segs.length === 0 || segs.includes("..")) return null;
  return segs.join("/");
}

/**
 * The 3DS texture URL modifier (§19.25.4): a requested name is mapped to the `packUrl` of a
 * `viewer.files` entry (the resolved dependencies) and nothing else. FE-7 L8: a name with folders
 * (`a/wood.png`) first matches by path, the entry whose path ends with it, so same-named textures
 * in two folders each show their own; then, as before, the lowercase basename (first entry
 * wins). The name itself is never fetched: anything else (other names, absolute URLs, `data:`
 * URIs, paths out of the pack) becomes an empty 1×1 `data:` image and is listed in `unresolved`.
 */
export function tdsTextureResolver(files: PackFile[], packUrl: (f: PackFile) => string, base: string, unresolved: string[]): (requested: string) => string {
  const byName = new Map<string, PackFile>();
  for (const f of files) {
    const k = textureBasename(f.rel);
    if (k && !byName.has(k)) byName.set(k, f);
  }
  const byPath = (requested: string): PackFile | undefined => {
    const want = textureRelPath(requested);
    if (!want || !want.includes("/")) return undefined;
    return files.find((f) => {
      const rel = f.rel.toLowerCase();
      return rel === want || rel.endsWith("/" + want);
    });
  };
  return (requested) => {
    if (requested === EMPTY_TEXTURE_URL) return requested;
    const f = byPath(requested) ?? byName.get(textureBasename(requested));
    const url = f ? packUrl(f) : null;
    if (url && allowedUrl(url, base)) return url;
    unresolved.push(requested);
    return EMPTY_TEXTURE_URL;
  };
}

async function fetchBytes(url: string, failed: string[]): Promise<ArrayBuffer> {
  const loader = new THREE.FileLoader(guardedManager(packBase(), failed));
  loader.setResponseType("arraybuffer");
  const buf = (await loader.loadAsync(url)) as ArrayBuffer;
  if (buf.byteLength > MAX_MESH_BYTES) throw new Error("The file is too large to preview");
  return buf;
}

/** STL (binary or ASCII) as one mesh with flat shading; vertex colours when the file has them. */
export function stlObject(buf: ArrayBuffer): THREE.Object3D {
  const geo = new STLLoader().parse(buf);
  const colors = (geo as THREE.BufferGeometry & { hasColors?: boolean }).hasColors === true;
  if (!geo.attributes.normal) geo.computeVertexNormals();
  const mat = new THREE.MeshStandardMaterial({ color: colors ? 0xffffff : 0xb9c0cc, vertexColors: colors, flatShading: true, roughness: 0.75, metalness: 0.05, side: THREE.DoubleSide });
  const mesh = new THREE.Mesh(geo, mat);
  mesh.name = "stl";
  const root = new THREE.Group();
  root.add(mesh);
  return root;
}

/** 3DS through TDSLoader with the texture resolver; waits (bounded) for the textures to load. */
export async function tdsObject(buf: ArrayBuffer, opts: ParseOptions, failed: string[]): Promise<THREE.Object3D> {
  const manager = new THREE.LoadingManager();
  const pending = { n: 0 };
  let settle: () => void = () => {};
  const done = new Promise<void>((r) => (settle = r));
  manager.setURLModifier(tdsTextureResolver(opts.files ?? [], opts.packUrl ?? ((f) => backend().packUrl(f)), packBase(), failed));
  manager.itemStart = ((orig) => (u: string) => {
    pending.n++;
    orig.call(manager, u);
  })(manager.itemStart);
  manager.itemEnd = ((orig) => (u: string) => {
    orig.call(manager, u);
    if (--pending.n <= 0) settle();
  })(manager.itemEnd);
  const loader = new TDSLoader(manager);
  // Names resolve from nothing: the 3DS file's own folder is never a base for its texture names.
  loader.setResourcePath("");
  const root = loader.parse(buf, "");
  forceDoubleSide(root);
  if (pending.n > 0) await Promise.race([done, new Promise((r) => setTimeout(r, opts.textureWaitMs ?? 5000))]);
  // A map that resolved to the empty image would turn its faces black: show the colour instead.
  root.traverse((o) => {
    const m = (o as THREE.Mesh).material;
    for (const mat of Array.isArray(m) ? m : m ? [m] : []) {
      const phong = mat as THREE.MeshPhongMaterial;
      for (const key of ["map", "bumpMap", "alphaMap", "specularMap"] as const) {
        const t = phong[key];
        if (t && (t.image as HTMLImageElement | undefined)?.src === EMPTY_TEXTURE_URL) {
          t.dispose();
          phong[key] = null;
          mat.needsUpdate = true;
        }
      }
    }
  });
  return root;
}

/** Counts a manager's loads in flight; `idle(ms)` resolves when none is left, or after `ms`. The
 *  viewer renders on demand, so a model is shown once its textures are in (bounded). */
function pendingLoads(manager: THREE.LoadingManager): { idle(ms: number): Promise<void> } {
  let n = 0;
  let wake: (() => void) | null = null;
  manager.itemStart = ((orig) => (u: string) => {
    n++;
    orig.call(manager, u);
  })(manager.itemStart);
  manager.itemEnd = ((orig) => (u: string) => {
    orig.call(manager, u);
    if (--n <= 0) wake?.();
  })(manager.itemEnd);
  return {
    idle: (ms) => (n <= 0 ? Promise.resolve() : Promise.race([new Promise<void>((r) => (wake = r)), new Promise<void>((r) => setTimeout(r, ms))])),
  };
}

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

/** The pack-relative key of a URL under `base` (contract v5 §19.26.8): the base and the `{pack}/`
 *  segment stripped, each segment percent-decoded, joined with `/` and lowercased. Null for a URL
 *  outside the base, without a path in the pack, or that does not decode. */
export function packKeyOf(url: string, base: string): string | null {
  if (!base || base.startsWith("data:") || base.startsWith("blob:")) return null;
  let href: string;
  try {
    // Normalizes scheme and host case, `\`, and `.`/`..` segments the way the request would.
    href = new URL(url, base).href;
  } catch {
    return null;
  }
  if (!href.startsWith(base)) return null;
  const rest = href.slice(base.length).replace(/[?#].*$/, "");
  const segs = rest.split("/");
  if (segs.length < 2) return null;
  try {
    const key = segs.slice(1).map((x) => decodeURIComponent(x)).join("/");
    return key ? key.toLowerCase() : null;
  } catch {
    return null;
  }
}

/**
 * The OBJ 8.3 alias modifier (contract v5 §19.26.8): a URL under the pack base whose key (see
 * {@link packKeyOf}) equals an entry's `alias` (lowercased) becomes `packUrl(entry)`. Anything else
 * is returned unchanged, so the guard still decides; an alias only ever maps to `packUrl` of a
 * listed file. Without alias entries it is the identity.
 */
export function objAliasResolver(files: readonly PackFile[], packUrl: (f: PackFile) => string, base: string): (url: string) => string {
  const byAlias = new Map<string, PackFile>();
  for (const f of files) {
    const a = f.alias?.toLowerCase();
    if (a && !byAlias.has(a)) byAlias.set(a, f);
  }
  if (byAlias.size === 0) return (u) => u;
  return (u) => {
    const key = packKeyOf(u, base);
    const f = key ? byAlias.get(key) : undefined;
    return f ? packUrl(f) : u;
  };
}

/** A `LoadingManager` that refuses URLs outside `base`; each refused URL is listed in `failed`.
 *  `map` (OBJ aliases) rewrites a URL first; its result is guarded like any other. */
export function guardedManager(base: string, failed: string[], map: (u: string) => string = (u) => u): THREE.LoadingManager {
  const manager = new THREE.LoadingManager();
  manager.setURLModifier((requested) => {
    const u = map(requested);
    if (allowedUrl(u, base)) return u;
    failed.push(u);
    return BLOCKED_URL;
  });
  manager.onError = (u) => {
    if (u !== BLOCKED_URL) failed.push(u);
  };
  return manager;
}

export const parseModel: Parser = async (format, url, opts = {}) => {
  const failed: string[] = [];
  const manager = guardedManager(packBase(), failed);
  const f = format.toLowerCase();
  if (f === "stl") return { root: stlObject(await fetchBytes(url, failed)), animations: [], failed };
  if (f === "3ds") return { root: await tdsObject(await fetchBytes(url, failed), opts, failed), animations: [], failed };
  if (f === "glb" || f === "gltf") {
    const g = await new GLTFLoader(manager).loadAsync(url);
    return { root: g.scene, animations: g.animations, failed };
  }
  if (f === "fbx") {
    // FBXLoader starts texture loads during the parse and resolves before they finish. The viewer
    // renders on demand, so a texture arriving later stayed black until the next interaction
    // (WP-76U bridge run): wait (bounded) for them, as OBJ and 3DS do. Loading is unchanged.
    const loads = pendingLoads(manager);
    const root = await new FBXLoader(manager).loadAsync(url);
    forceDoubleSide(root); // FBX exports from the packs have back-faces culled wrongly (S3)
    await loads.idle(opts.textureWaitMs ?? 5000);
    return { root, animations: root.animations, failed };
  }
  if (f === "obj") {
    // 8.3 texture names in the MTL resolve through `viewer.files` aliases (§19.26.8).
    const base = packBase();
    const manager = guardedManager(base, failed, objAliasResolver(opts.files ?? [], opts.packUrl ?? ((p) => backend().packUrl(p)), base));
    const loads = pendingLoads(manager);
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
    // MTL textures load after the parse: wait (bounded) so the first render shows them.
    await loads.idle(opts.textureWaitMs ?? 5000);
    return { root, animations: [], failed };
  }
  throw new Error(`No 3D loader for format "${format}"`);
};
