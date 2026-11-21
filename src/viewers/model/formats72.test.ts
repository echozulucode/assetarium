// WP-72U (contract v5 §19.25.4): STL (binary and ASCII) and 3DS through the model viewer's parsers,
// the 3DS texture resolver (lowercase basename → `viewer.files[].packPath` only, anything else an
// empty 1×1 data: image), and disposal back to zero after switching STL → 3DS → glTF.
import * as THREE from "three";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../../api/backend";
import { build3ds, buildStlAscii, buildStlBinary, stlTriangles } from "../../api/mocklib/models";
import type { PackFile } from "../../api/types";
import { setBackend } from "../../app/backendRef";
import { buildGlb } from "../fixtures/glb";
import { EMPTY_TEXTURE_URL, parseModel, stlObject, tdsObject, tdsTextureResolver, textureBasename, type Parser } from "./parsers";
import { countTriangles, ModelSession } from "./session";

const PACK = "pack://localhost/";
const packUrl = (f: PackFile) => PACK + f.packPath;
const pf = (rel: string): PackFile => ({ rel, packPath: `samples/${rel.split("/").map(encodeURIComponent).join("/")}`, size: 1 });
const ab = (b: Uint8Array) => b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;
const dataUrl = (b: Uint8Array, mime = "application/octet-stream") => {
  let bin = "";
  for (let i = 0; i < b.length; i += 0x8000) bin += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return `data:${mime};base64,${btoa(bin)}`;
};

beforeEach(() => {
  // A backend whose pack files live under pack://localhost/ (the Tauri shape) for packBase().
  setBackend({ kind: "tauri", packUrl } as unknown as Backend);
});
afterEach(() => vi.restoreAllMocks());

/** Images the texture loaders create (jsdom never loads them; their `src` is what was asked for). */
function captureImages(): () => string[] {
  const made: HTMLImageElement[] = [];
  const orig = document.createElementNS.bind(document);
  vi.spyOn(document, "createElementNS").mockImplementation(((ns: string, name: string) => {
    const el = orig(ns, name);
    if (name === "img") made.push(el as HTMLImageElement);
    return el;
  }) as typeof document.createElementNS);
  return () => made.map((i) => i.getAttribute("src") ?? "");
}

describe("STL", () => {
  it("parses the binary fixture: size 84 + 50·n, n triangles, flat normals", () => {
    const bytes = buildStlBinary("gear");
    const n = stlTriangles("gear").length;
    expect(bytes.length).toBe(84 + 50 * n);
    const root = stlObject(ab(bytes));
    expect(countTriangles(root)).toBe(n);
    const mesh = root.children[0] as THREE.Mesh;
    expect(mesh.geometry.attributes.normal.count).toBe(n * 3);
    expect((mesh.material as THREE.MeshStandardMaterial).flatShading).toBe(true);
  });

  it("parses the ASCII fixture to the same triangles and bounds as the binary one", () => {
    const bin = stlObject(ab(buildStlBinary("plinth")));
    const asc = stlObject(ab(new TextEncoder().encode(buildStlAscii("plinth"))));
    expect(countTriangles(asc)).toBe(stlTriangles("plinth").length);
    const b1 = new THREE.Box3().setFromObject(bin);
    const b2 = new THREE.Box3().setFromObject(asc);
    expect(b2.min.toArray().map((x) => +x.toFixed(4))).toEqual(b1.min.toArray().map((x) => +x.toFixed(4)));
    expect(b2.max.toArray().map((x) => +x.toFixed(4))).toEqual(b1.max.toArray().map((x) => +x.toFixed(4)));
  });

  it("loads through parseModel from a URL (bytes via the pack rule)", async () => {
    const r = await parseModel("stl", dataUrl(buildStlBinary("gear"), "model/stl"));
    expect(countTriangles(r.root)).toBe(stlTriangles("gear").length);
    expect(r.failed).toEqual([]);
  });
});

describe("3DS texture names (§19.25.4)", () => {
  const files = [pf("models/3ds/textures/crate_diffuse.png"), pf("models/3ds/stone.TGA")];

  it("maps a name's lowercase basename to viewer.files[].packPath, whatever its case or folder", () => {
    const unresolved: string[] = [];
    const resolve = tdsTextureResolver(files, packUrl, PACK, unresolved);
    const crate = PACK + files[0].packPath;
    expect(resolve("Crate_Diffuse.PNG")).toBe(crate);
    expect(resolve("CRATE_DIFFUSE.png")).toBe(crate);
    expect(resolve("maps\\textures\\crate_diffuse.png")).toBe(crate);
    expect(resolve("C:\\art\\crate_diffuse.PNG")).toBe(crate);
    expect(resolve("STONE.tga")).toBe(PACK + files[1].packPath);
    expect(unresolved).toEqual([]);
  });

  it("resolves anything else to an empty 1×1 data: image and never passes the name through", () => {
    const unresolved: string[] = [];
    const resolve = tdsTextureResolver(files, packUrl, PACK, unresolved);
    const hostile = ["missing.png", "../../secret.png", "https://example.com/x.png", "data:image/png;base64,AAAA", "file:///etc/passwd", "", "textures/"];
    for (const h of hostile) expect(resolve(h), h).toBe(EMPTY_TEXTURE_URL);
    expect(unresolved).toEqual(hostile);
    expect(EMPTY_TEXTURE_URL.startsWith("data:image/png;base64,")).toBe(true);
  });

  it("refuses a target whose URL is outside the pack base (a broken packUrl)", () => {
    const unresolved: string[] = [];
    const resolve = tdsTextureResolver(files, () => "https://elsewhere.example/crate_diffuse.png", PACK, unresolved);
    expect(resolve("crate_diffuse.png")).toBe(EMPTY_TEXTURE_URL);
    expect(unresolved).toEqual(["crate_diffuse.png"]);
  });

  it("FE-7 L8: a name with folders matches its own file by path before the basename", () => {
    const unresolved: string[] = [];
    const two = [pf("Mesh/a/wood.png"), pf("Mesh/b/wood.png"), pf("Mesh/stone.png")];
    const resolve = tdsTextureResolver(two, packUrl, PACK, unresolved);
    expect(resolve("a/wood.png")).toBe(PACK + two[0].packPath);
    expect(resolve("B\\WOOD.PNG")).toBe(PACK + two[1].packPath);
    expect(resolve("./b/wood.png")).toBe(PACK + two[1].packPath);
    // No folder, or a path that is not a pack path: the basename rule (first entry wins).
    expect(resolve("wood.png")).toBe(PACK + two[0].packPath);
    expect(resolve("c/wood.png")).toBe(PACK + two[0].packPath);
    expect(resolve("C:\\art\\b\\wood.png")).toBe(PACK + two[0].packPath);
    expect(resolve("../b/wood.png")).toBe(PACK + two[0].packPath);
    expect(resolve("x/stone.png")).toBe(PACK + two[2].packPath);
    expect(unresolved).toEqual([]);
    expect(resolve("../../secret.png")).toBe(EMPTY_TEXTURE_URL);
  });

  it("basename: last segment after / or \\, lowercased", () => {
    expect(textureBasename("A/B\\C.PNG")).toBe("c.png");
    expect(textureBasename("x")).toBe("x");
  });

  it("the 3DS fixture's textures are requested only at files[].packPath or the empty image", async () => {
    const srcs = captureImages();
    const failed: string[] = [];
    const root = await tdsObject(ab(build3ds({ diffuseMap: "Crate_Diffuse.PNG", bumpMap: "STONE_BU.TGA" })), { files, packUrl, textureWaitMs: 0 }, failed);
    expect(countTriangles(root)).toBe(12);
    expect(srcs()).toEqual([PACK + files[0].packPath, EMPTY_TEXTURE_URL]);
    expect(failed).toEqual(["STONE_BU.TGA"]);
    const mesh = root.children[0] as THREE.Mesh;
    expect((mesh.material as THREE.MeshPhongMaterial).map).toBeTruthy();
    expect(mesh.geometry.attributes.uv.count).toBe(24);
  });

  it("with no files, every texture name becomes the empty image", async () => {
    const srcs = captureImages();
    const failed: string[] = [];
    await tdsObject(ab(build3ds({ diffuseMap: "Crate_Diffuse.PNG" })), { files: [], packUrl, textureWaitMs: 0 }, failed);
    expect(srcs()).toEqual([EMPTY_TEXTURE_URL]);
    expect(failed).toEqual(["Crate_Diffuse.PNG"]);
  });
});

describe("disposal across formats", () => {
  /** Live GPU-side objects of the loaded models: registered on load, removed on `dispose`. */
  function tracker() {
    const live = { geometry: new Set<object>(), material: new Set<object>(), texture: new Set<object>() };
    const seen = new Set<object>();
    const reg = (kind: keyof typeof live, o: THREE.EventDispatcher<{ dispose: object }> & object) => {
      if (seen.has(o)) return;
      seen.add(o);
      live[kind].add(o);
      (o as unknown as THREE.EventDispatcher).addEventListener("dispose" as never, (() => live[kind].delete(o)) as never);
    };
    const track = (root: THREE.Object3D) =>
      root.traverse((o) => {
        const m = o as THREE.Mesh;
        if (m.geometry) reg("geometry", m.geometry);
        for (const mat of Array.isArray(m.material) ? m.material : m.material ? [m.material] : []) {
          reg("material", mat);
          for (const v of Object.values(mat)) if (v && (v as THREE.Texture).isTexture) reg("texture", v as THREE.Texture);
        }
      });
    const counts = () => ({ geometries: live.geometry.size, materials: live.material.size, textures: live.texture.size });
    return { track, counts };
  }

  it("counters go back to 0 after switching STL → 3DS → glTF and closing", async () => {
    const t = tracker();
    const files = [pf("models/3ds/textures/crate_diffuse.png")];
    const parser: Parser = async (format, url) => {
      const r = await parseModel(format, url, { files, packUrl, textureWaitMs: 0 });
      t.track(r.root);
      return r;
    };
    const s = new ModelSession(parser);
    const zero = { geometries: 0, materials: 0, textures: 0 };

    await s.load(dataUrl(buildStlBinary("gear")), "stl");
    expect(t.counts()).toEqual({ geometries: 1, materials: 1, textures: 0 });

    await s.load(dataUrl(build3ds({ diffuseMap: "Crate_Diffuse.PNG" })), "3ds");
    // The STL's geometry and material are gone; only the 3DS's are live (one texture: the crate).
    expect(t.counts()).toEqual({ geometries: 1, materials: 1, textures: 1 });

    await s.load(dataUrl(buildGlb({ clips: ["Sway"], texture: false }), "model/gltf-binary"), "glb");
    expect(t.counts().textures).toBe(0);
    expect(t.counts().geometries).toBeGreaterThan(0);

    s.dispose();
    expect(t.counts()).toEqual(zero);
  });

  it("the same cycle repeated leaves nothing behind", async () => {
    const t = tracker();
    const parser: Parser = async (format, url) => {
      const r = await parseModel(format, url, { files: [pf("t/crate_diffuse.png")], packUrl, textureWaitMs: 0 });
      t.track(r.root);
      return r;
    };
    const s = new ModelSession(parser);
    const urls: [string, string][] = [
      [dataUrl(buildStlBinary("plinth")), "stl"],
      [dataUrl(new TextEncoder().encode(buildStlAscii("gear"))), "stl"],
      [dataUrl(build3ds({ diffuseMap: "crate_diffuse.png", bumpMap: "nope.tga" })), "3ds"],
      [dataUrl(buildGlb({ clips: [], texture: false })), "glb"],
    ];
    for (let i = 0; i < 3; i++) for (const [u, f] of urls) await s.load(u, f);
    s.dispose();
    expect(t.counts()).toEqual({ geometries: 0, materials: 0, textures: 0 });
  });
});
