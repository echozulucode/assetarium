// WP-76U UI tests (contract v5 §19.26): the SWF scrubber in the raster viewer (renders from the mock
// timeline, play/pause and keys, a failed frame keeps the previous picture, prefetch bounds, asset
// switch), the OBJ 8.3 alias resolver (§19.26.8), the `.blend` raster view (§19.26.3), the hidden
// default with txt (§19.26.1) and the new mock samples.
import { act } from "react";
import * as THREE from "three";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../api/mock";
import { OBJ_TEXTURE } from "../api/mocklib/formats";
import { generateCatalog, SAMPLES_PACK } from "../api/mocklib/generate";
import { buildObjCrate, buildObjCrateMtl } from "../api/mocklib/models";
import type { AssetView, PackFile } from "../api/types";
import { useApp } from "../stores/appStore";
import { DEFAULT_HIDDEN_FORMATS, formatListText } from "../stores/hiddenFormats";
import { AssetViewer } from "../viewers/AssetViewer";
import { allowedUrl, BLOCKED_URL, guardedManager, objAliasResolver, packKeyOf, parseModel } from "../viewers/model/parsers";
import { setFrameLoader } from "../viewers/raster/SwfScrubber";
import { FrameLoadError, type FrameLoad } from "../viewers/raster/scrubMath";
import { backend, setBackend } from "./backendRef";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let root: Root | null = null;
let host: HTMLElement | null = null;

function mount(el: React.ReactElement): void {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(el));
}

async function until(cond: () => boolean, what: string, ms = 3000): Promise<void> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (cond()) return;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 5));
    });
  }
  if (cond()) return;
  throw new Error(`timed out waiting for ${what}`);
}

const $ = <T extends Element = HTMLElement>(sel: string): T | null => document.body.querySelector(sel) as T | null;
const $$ = (sel: string) => [...document.body.querySelectorAll<HTMLElement>(sel)];
const click = (el: Element | undefined | null) => act(() => (el as HTMLElement).click());
const key = (el: Element, k: string) => act(() => void el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })));

let dpr = 1;
let restoreLoader: FrameLoad | null = null;
beforeEach(() => {
  dpr = 1;
  Object.defineProperty(window, "devicePixelRatio", { configurable: true, get: () => dpr });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
  if (restoreLoader) setFrameLoader(restoreLoader);
  restoreLoader = null;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const COUNT = 40;

async function withMock() {
  const mock = createMockBackend({ count: COUNT, samples: true });
  const spies = {
    thumbnailUrl: vi.fn(mock.thumbnailUrl),
    frameUrl: vi.fn(mock.frameUrl),
    packUrl: vi.fn(mock.packUrl),
  };
  setBackend({ ...mock, ...spies });
  await useApp.getState().init();
  return { mock, ...spies };
}

const sample = (name: string) => {
  const a = generateCatalog(COUNT, 7, true).assets.find((x) => x.pack === SAMPLES_PACK && x.name === name);
  if (!a) throw new Error(`no sample ${name}`);
  return a;
};
const viewOf = (name: string): Promise<AssetView> => backend().getAssetView(sample(name).id);

/** A frame loader the test drives: records URLs and concurrency; `fail` frames reject; `hold`
 *  keeps requests open until released. */
/** `fail`: the frame fails for good (404); `flaky`: the first request fails with a 503 (FE-8 L7). */
function testLoader(opts: { fail?: (url: string) => boolean; flaky?: (url: string) => boolean; hold?: boolean; delayMs?: number } = {}) {
  const calls: string[] = [];
  const signals: AbortSignal[] = [];
  const held: (() => void)[] = [];
  let inFlight = 0;
  let maxInFlight = 0;
  const load: FrameLoad = (url, signal) =>
    new Promise<void>((resolve, reject) => {
      calls.push(url);
      signals.push(signal);
      inFlight++;
      maxInFlight = Math.max(maxInFlight, inFlight);
      const done = (ok: boolean, status?: number) => {
        inFlight--;
        if (ok) resolve();
        else reject(new FrameLoadError(status));
      };
      signal.addEventListener("abort", () => done(false), { once: true });
      const flaky = !!opts.flaky?.(url) && calls.filter((c) => c === url).length === 1;
      if (opts.hold) held.push(() => !signal.aborted && done(true));
      else if (flaky) setTimeout(() => !signal.aborted && done(false, 503), opts.delayMs ?? 0);
      else setTimeout(() => !signal.aborted && done(!opts.fail?.(url), 404), opts.delayMs ?? 0);
    });
  restoreLoader = setFrameLoader(load);
  return {
    calls,
    signals,
    get maxInFlight() {
      return maxInFlight;
    },
    release: () => held.splice(0).forEach((f) => f()),
  };
}

const scrubber = () => $("[data-testid=swf-scrubber]");
const index = () => Number(scrubber()!.dataset.index);
const label = () => $("[data-testid=swf-frame-label]")!.textContent;
const img = () => $<HTMLImageElement>("[data-testid=raster-image]");

// ---- SWF scrubber ------------------------------------------------------------------------------------------

describe("SWF scrubber (§19.26.5)", () => {
  it("renders from the mock timeline with thumb frame URLs only (no pack URL, no still render)", async () => {
    const { frameUrl, packUrl, thumbnailUrl } = await withMock();
    const loader = testLoader();
    const view = await viewOf("intro_scene");
    const tl = view.viewer.view!.timeline!;
    expect([tl.frames, tl.frameRate, tl.sample.length, tl.sizes]).toEqual([48, 24, 48, [512, 1024]]);
    mount(<AssetViewer view={view} extras={null} />);
    await until(() => !!scrubber() && !!img(), "scrubber and first frame");
    expect(label()).toBe("frame 1 / 48");
    const range = $<HTMLInputElement>("input[type=range][aria-label=Frame]")!;
    expect([range.min, range.max, range.value]).toEqual(["0", "47", "0"]);
    expect($$("[data-tick]").length).toBe(48);
    // DPR 1 and a narrow (unmeasured) viewport: 512 px frames, with the view's version
    expect(frameUrl).toHaveBeenCalledWith({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 512, 1);
    expect(scrubber()!.dataset.frameSize).toBe("512");
    expect(img()!.getAttribute("src")).toBe(frameUrl.mock.results[0].value);
    expect(loader.calls[0]).toBe(frameUrl.mock.results[0].value);
    expect(packUrl).not.toHaveBeenCalled();
    expect(thumbnailUrl).not.toHaveBeenCalled();
    expect($$("img").every((i) => !(i.getAttribute("src") ?? "").toLowerCase().includes(".swf"))).toBe(true);
  });

  it("asks 1024 px frames at DPR 2", async () => {
    const { frameUrl } = await withMock();
    testLoader();
    dpr = 2;
    mount(<AssetViewer view={await viewOf("intro_scene")} extras={null} />);
    await until(() => !!scrubber(), "scrubber");
    expect(frameUrl.mock.calls[0][1]).toBe(1024);
    expect(scrubber()!.dataset.frameSize).toBe("1024");
  });

  it("play advances by the sample durations and loops; space and the button pause; ←/→ step", async () => {
    await withMock();
    testLoader();
    mount(<AssetViewer view={await viewOf("intro_scene")} extras={null} />);
    await until(() => !!img(), "first frame");
    const el = scrubber()!;
    // seek near the end, then play: it wraps to the first sample
    const range = $<HTMLInputElement>("input[type=range]")!;
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(range, "46");
      range.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(index()).toBe(46);
    expect(label()).toBe("frame 47 / 48");
    click($("button[aria-label=Play]"));
    expect(scrubber()!.dataset.playing).toBe("1");
    await until(() => index() === 0 || index() === 1, "loop back to the first sample", 2000);
    // space pauses
    key(el, " ");
    expect(scrubber()!.dataset.playing).toBe("0");
    const at = index();
    await act(async () => {
      await new Promise((r) => setTimeout(r, 120));
    });
    expect(index()).toBe(at);
    // →, →, ← step one sample each (and keep it paused)
    key(el, "ArrowRight");
    key(el, "ArrowRight");
    key(el, "ArrowLeft");
    expect(index()).toBe(at + 1);
    expect(scrubber()!.dataset.playing).toBe("0");
    // space plays again, the button pauses
    key(el, " ");
    expect(scrubber()!.dataset.playing).toBe("1");
    click($("button[aria-label=Pause]"));
    expect(scrubber()!.dataset.playing).toBe("0");
    // the keys also work on the focused viewer itself
    key($("[data-viewer=raster]")!, "ArrowRight");
    expect(index()).toBe(at + 2);
  });

  it("a failed frame keeps the previous image and marks its tick", async () => {
    const { frameUrl } = await withMock();
    const view = await viewOf("intro_scene");
    const urlFor = (f: number) => backend().frameUrl({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 512, f);
    const bad = urlFor(3);
    testLoader({ fail: (u) => u === bad });
    frameUrl.mockClear();
    mount(<AssetViewer view={view} extras={null} />);
    await until(() => !!img(), "first frame");
    key(scrubber()!, "ArrowRight");
    await until(() => img()!.getAttribute("src") === urlFor(2), "frame 2 shown");
    key(scrubber()!, "ArrowRight");
    await until(() => !!$("[data-tick='2'][data-failed='1']"), "failed tick");
    expect(label()).toBe("frame 3 / 48");
    expect(img()!.getAttribute("src")).toBe(urlFor(2));
    expect($("[data-viewer=raster]")!.dataset.shownFrame).toBe("2");
    expect($$("[data-failed='1']").map((t) => t.dataset.tick)).toEqual(["2"]);
    // no problem notice: a picture is still shown
    expect($("[data-viewer=raster]")!.textContent).not.toContain("could not be rendered");
    key(scrubber()!, "ArrowRight");
    await until(() => img()!.getAttribute("src") === urlFor(4), "frame 4 shown");
  });

  it("a frame dropped with a 503 is asked again and shown (FE-8 L7)", async () => {
    await withMock();
    const view = await viewOf("intro_scene");
    const urlFor = (f: number) => backend().frameUrl({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 512, f);
    const flaky = urlFor(2);
    const loader = testLoader({ flaky: (u) => u === flaky });
    mount(<AssetViewer view={view} extras={null} />);
    await until(() => !!img(), "first frame");
    key(scrubber()!, "ArrowRight");
    await until(() => img()!.getAttribute("src") === urlFor(2), "frame 2 shown after its retry");
    expect(loader.calls.filter((u) => u === flaky).length).toBe(2);
    expect($$("[data-failed='1']")).toEqual([]);
  });

  it("while playing, prefetch keeps at most 2 requests in flight and at most 4 frames ahead", async () => {
    const { frameUrl } = await withMock();
    const loader = testLoader({ delayMs: 15 });
    const view = await viewOf("intro_scene");
    mount(<AssetViewer view={view} extras={null} />);
    await until(() => !!img(), "first frame");
    click($("button[aria-label=Play]"));
    await until(() => index() >= 6, "playback", 3000);
    click($("button[aria-label=Pause]"));
    expect(loader.maxInFlight).toBeLessThanOrEqual(2);
    const frames = frameUrl.mock.calls.map((c) => c[2] as number);
    const shown = view.viewer.view!.timeline!.sample[index()];
    expect(Math.max(...frames)).toBeLessThanOrEqual(shown + 4);
    expect(loader.calls.length).toBe(new Set(loader.calls).size); // each frame loaded once
  });

  it("an asset switch cancels the frames in flight", async () => {
    await withMock();
    const loader = testLoader({ hold: true });
    mount(<AssetViewer view={await viewOf("intro_scene")} extras={null} />);
    await until(() => loader.calls.length === 1, "first request");
    loader.release();
    await until(() => !!img(), "first frame");
    click($("button[aria-label=Play]"));
    await until(() => loader.calls.length === 3, "prefetch in flight");
    const live = loader.signals.slice(1);
    expect(live.length).toBe(2);
    const other = await viewOf("badge_shield");
    act(() => root!.render(<AssetViewer view={other} extras={null} />));
    expect(live.every((s) => s.aborted)).toBe(true);
    expect(scrubber()).toBeNull();
  });

  it("pause stops prefetching", async () => {
    await withMock();
    const loader = testLoader({ hold: true });
    mount(<AssetViewer view={await viewOf("intro_scene")} extras={null} />);
    await until(() => loader.calls.length === 1, "first request");
    loader.release();
    await until(() => !!img(), "first frame");
    click($("button[aria-label=Play]"));
    await until(() => loader.calls.length === 3, "prefetch in flight");
    const pending = loader.signals.slice(1);
    click($("button[aria-label=Pause]"));
    expect(pending.every((s) => s.aborted)).toBe(true);
  });

  it("an SWF with one frame (no timeline) keeps the still render and no scrubber", async () => {
    const { thumbnailUrl, frameUrl } = await withMock();
    const view = await viewOf("title_card");
    expect(view.viewer.view!.timeline).toBeUndefined();
    mount(<AssetViewer view={view} extras={null} />);
    expect(scrubber()).toBeNull();
    expect(thumbnailUrl).toHaveBeenCalledTimes(1);
    expect(frameUrl).not.toHaveBeenCalled();
  });

  it("the 300-frame banner is sampled to 120 and its frame 151 fails in the mock", async () => {
    await withMock();
    const view = await viewOf("loop_banner");
    const tl = view.viewer.view!.timeline!;
    expect([tl.frames, tl.frameRate, tl.sample.length, tl.sample[60], tl.sample[119]]).toEqual([300, 30, 120, 151, 300]);
    expect([view.viewer.view!.width, view.viewer.view!.height]).toEqual([468, 60]);
  });
});

// ---- OBJ 8.3 aliases ---------------------------------------------------------------------------------------

describe("OBJ alias resolver (§19.26.8)", () => {
  const BASE = "http://pack.localhost/";
  const files: PackFile[] = [
    { rel: "Dungeon Pack/obj/crate.mtl", packPath: "dungeon/Dungeon%20Pack/obj/crate.mtl", size: 256 },
    { rel: "Dungeon Pack/obj/WoodTexture.png", packPath: "dungeon/Dungeon%20Pack/obj/WoodTexture.png", size: 32768, alias: "dungeon pack/obj/woodte~1.png" },
  ];
  const packUrl = (f: PackFile) => BASE + f.packPath;
  const target = BASE + "dungeon/Dungeon%20Pack/obj/WoodTexture.png";

  it("maps an alias URL (any case, percent-encoded or not) to packUrl(entry)", () => {
    const r = objAliasResolver(files, packUrl, BASE);
    for (const u of [
      BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG",
      BASE + "dungeon/Dungeon%20Pack/obj/woodte~1.png",
      BASE + "dungeon/Dungeon Pack/obj/WoodTe~1.Png",
      BASE + "dungeon/DUNGEON%20PACK/OBJ/WOODTE%7E1.PNG",
      "HTTP://PACK.LOCALHOST/dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG",
      BASE + "dungeon/Dungeon%20Pack/tex/../obj/WOODTE~1.PNG",
    ])
      expect(r(u), u).toBe(target);
    expect(packKeyOf(BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG", BASE)).toBe("dungeon pack/obj/woodte~1.png");
  });

  it("works on every backend's pack base (pack://, the bridge's /pack/)", () => {
    for (const base of ["pack://localhost/", "http://127.0.0.1:1430/pack/"]) {
      const r = objAliasResolver(files, (f) => base + f.packPath, base);
      expect(r(base + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG")).toBe(base + "dungeon/Dungeon%20Pack/obj/WoodTexture.png");
    }
  });

  it("leaves a non-alias URL unchanged", () => {
    const r = objAliasResolver(files, packUrl, BASE);
    for (const u of [BASE + "dungeon/Dungeon%20Pack/obj/crate.mtl", BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~2.PNG", BASE + "other/Dungeon%20Pack/obj/x.png", BASE + "dungeon", "data:image/png;base64,AA=="])
      expect(r(u), u).toBe(u);
    // the alias is pack-relative: it does not match in another folder
    expect(r(BASE + "dungeon/obj/WOODTE~1.PNG")).toBe(BASE + "dungeon/obj/WOODTE~1.PNG");
  });

  it("an off-base URL is still blocked, even when its path looks like an alias", () => {
    const failed: string[] = [];
    const m = guardedManager(BASE, failed, objAliasResolver(files, packUrl, BASE));
    expect(m.resolveURL(BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG")).toBe(target);
    for (const u of ["https://evil.example/dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG", "file:///C:/dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG", "http://pack.localhost.evil/dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG"]) {
      expect(m.resolveURL(u), u).toBe(BLOCKED_URL);
    }
    expect(failed.length).toBe(3);
  });

  it("an alias never maps outside the pack base (only packUrl of a listed file)", () => {
    const failed: string[] = [];
    const evil = objAliasResolver([{ ...files[1], packPath: "x" }], () => "https://evil.example/x.png", BASE);
    const m = guardedManager(BASE, failed, evil);
    expect(m.resolveURL(BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG")).toBe(BLOCKED_URL);
    expect(allowedUrl(target, BASE)).toBe(true);
  });

  it("without alias entries it is today's behaviour", () => {
    const plain = files.map(({ alias: _alias, ...f }) => f);
    const r = objAliasResolver(plain, packUrl, BASE);
    const u = BASE + "dungeon/Dungeon%20Pack/obj/WOODTE~1.PNG";
    expect(r(u)).toBe(u);
    const a: string[] = [];
    const b: string[] = [];
    const before = guardedManager(BASE, a);
    const after = guardedManager(BASE, b, r);
    for (const x of [u, "https://evil.example/a.png", "data:image/png;base64,AA==", BASE + "dungeon/a.png"]) expect(after.resolveURL(x), x).toBe(before.resolveURL(x));
    expect(b).toEqual(a);
    // and with no base (mock), nothing is an alias
    expect(objAliasResolver(files, packUrl, "data:application/octet-stream;base64,")(u)).toBe(u);
  });

  it("parseModel('obj') loads the MTL's 8.3 texture name from the aliased file, never the short name", async () => {
    const mock = createMockBackend({ count: COUNT, samples: true });
    const view = await (async () => {
      setBackend(mock);
      await useApp.getState().init();
      return viewOf("wood_crate");
    })();
    const v = view.viewer;
    expect([v.kind, v.format]).toEqual(["model", "obj"]);
    const tex = v.files.find((f) => f.alias)!;
    expect(tex.alias).toBe(`${tex.rel.slice(0, tex.rel.lastIndexOf("/"))}/${OBJ_TEXTURE.short}`.toLowerCase());
    expect(tex.rel.endsWith(OBJ_TEXTURE.file)).toBe(true);
    // A Tauri-like backend: hierarchical pack URLs; fetch serves the OBJ and the MTL.
    const pack = (f: PackFile) => BASE + f.packPath;
    const packUrl = vi.fn(pack);
    setBackend({ ...mock, kind: "tauri", packUrl });
    const served: Record<string, string> = {
      [pack(v.main!)]: buildObjCrate("wood_crate.mtl"),
      [pack(v.files[0])]: buildObjCrateMtl(OBJ_TEXTURE.short),
    };
    const fetched: string[] = [];
    vi.stubGlobal("fetch", async (req: Request | string) => {
      const u = typeof req === "string" ? req : req.url;
      fetched.push(u);
      return served[u] !== undefined ? new Response(served[u], { status: 200 }) : new Response("", { status: 404 });
    });
    const r = await parseModel("obj", pack(v.main!), { files: v.files, packUrl, textureWaitMs: 50 });
    expect(fetched).toEqual([pack(v.main!), pack(v.files[0])]);
    // the texture request went to the resolved file through packUrl(entry) …
    expect(packUrl).toHaveBeenCalledWith(tex);
    let map: string | undefined;
    r.root.traverse((o) => {
      const m = (o as { material?: { map?: { name?: string } } }).material;
      if (m?.map) map = "set";
    });
    expect(map).toBe("set");
    // … and nothing asked for the short name or anything off the pack base
    expect(fetched.some((u) => /~1/i.test(u))).toBe(false);
    expect(r.failed.filter((u) => !u.startsWith(BASE))).toEqual([]);
  });
});

// ---- .blend, FBX-only, hidden default ----------------------------------------------------------------------

describe(".blend raster view (§19.26.3)", () => {
  it("has sizes [1024] and picks 1024 at DPR 1 and 2 (thumb only, no pack URL)", async () => {
    const { thumbnailUrl, packUrl, frameUrl } = await withMock();
    const view = await viewOf("ninja_kit_source");
    expect(view.detail.media).toBe("source");
    expect(view.viewer.kind).toBe("raster");
    expect(view.viewer.view!.sizes).toEqual([1024]);
    expect([view.viewer.view!.width, view.viewer.view!.height]).toEqual([128, 68]);
    for (const d of [1, 2]) {
      dpr = d;
      thumbnailUrl.mockClear();
      mount(<AssetViewer view={view} extras={null} />);
      expect($("[data-viewer=raster]")!.dataset.viewSize, `DPR ${d}`).toBe("1024");
      expect($("[data-viewer=raster]")!.dataset.format).toBe("blend");
      expect(thumbnailUrl).toHaveBeenCalledWith({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 1024);
      expect(scrubber()).toBeNull();
      act(() => root!.unmount());
      host!.remove();
    }
    expect(packUrl).not.toHaveBeenCalled();
    expect(frameUrl).not.toHaveBeenCalled();
  });
});

describe("FBX-only samples (§19.26.2)", () => {
  it("are model assets with a card thumbnail and the 3D viewer", async () => {
    const { mock } = await withMock();
    for (const n of ["training_dummy", "supply_barrel", "street_lantern"]) {
      const a = sample(n);
      expect(a.formats).toEqual(["fbx"]);
      const card = (await mock.getCards((await mock.getAppState()).catalog!.generation, [a.row])).cards[0];
      expect(card.thumbVersion, n).not.toBe("");
      expect(mock.thumbnailUrl(card, 256), n).toMatch(/^data:image\/svg/);
      const v = (await viewOf(n)).viewer;
      expect([v.kind, v.format], n).toEqual(["model", "fbx"]);
    }
  });

  // Bridge run: the FBX-only box's texture loaded, but the on-demand viewer showed it black until
  // the first orbit, because parseModel('fbx') resolved before the texture arrived.
  it("parseModel('fbx') waits (bounded) for its textures before resolving", async () => {
    await withMock();
    const BASE = "http://pack.localhost/";
    setBackend({ ...backend(), kind: "tauri", packUrl: (f: PackFile) => BASE + f.packPath });
    const fbxUrl = `${BASE}wp76/fbx/quad.fbx`;
    vi.stubGlobal("fetch", async (req: Request | string) => {
      const u = typeof req === "string" ? req : req.url;
      return u === fbxUrl ? new Response(ASCII_TEXTURED_QUAD_FBX, { status: 200 }) : new Response("", { status: 404 });
    });
    const image = { width: 1, height: 1 } as unknown as HTMLImageElement;
    const requested: string[] = [];
    vi.spyOn(THREE.ImageLoader.prototype, "load").mockImplementation(function (this: THREE.ImageLoader, url: string, onLoad?: (img: HTMLImageElement) => void) {
      const u = this.manager.resolveURL((this.path ?? "") + url);
      requested.push(u);
      this.manager.itemStart(u);
      setTimeout(() => {
        onLoad?.(image);
        this.manager.itemEnd(u);
      }, 40);
      return image;
    });
    const r = await parseModel("fbx", fbxUrl, { textureWaitMs: 2000 });
    expect(requested).toEqual([`${BASE}wp76/fbx/textures/quad.png`]);
    let map: THREE.Texture | undefined;
    r.root.traverse((o) => {
      const m = (o as THREE.Mesh).material as THREE.MeshPhongMaterial | undefined;
      if (m?.map) map = m.map;
    });
    expect(map?.image).toBe(image);
    // bounded: a texture that never arrives does not hold the model back
    vi.spyOn(THREE.ImageLoader.prototype, "load").mockImplementation(function (this: THREE.ImageLoader, url: string) {
      this.manager.itemStart(this.manager.resolveURL((this.path ?? "") + url));
      return image;
    });
    const t0 = Date.now();
    await parseModel("fbx", fbxUrl, { textureWaitMs: 60 });
    expect(Date.now() - t0).toBeLessThan(1000);
  });
});

/** An ASCII FBX 7.4 quad with a white material and a texture `textures/quad.png` connected
 *  `OP … "DiffuseColor"` through a `Video` (as the WP-76A1 scene builder's `textured_quad` writes
 *  it, with relative file names only). */
const ASCII_TEXTURED_QUAD_FBX = `; FBX 7.4.0 project file
FBXHeaderExtension:  {
	FBXHeaderVersion: 1003
	FBXVersion: 7400
}
GlobalSettings:  {
	Version: 1000
	Properties70:  {
	}
}
Objects:  {
	Geometry: 2000, "Geometry::g2000", "Mesh" {
		Vertices: *12 {
			a: -1,-1,0,1,-1,0,1,1,0,-1,1,0
		}
		PolygonVertexIndex: *4 {
			a: 0,1,2,-4
		}
		GeometryVersion: 124
		LayerElementUV: 0 {
			Version: 101
			Name: "UVMap"
			MappingInformationType: "ByVertice"
			ReferenceInformationType: "Direct"
			UV: *8 {
				a: 0,0,1,0,1,1,0,1
			}
		}
	}
	Model: 1000, "Model::Mesh", "Mesh" {
		Version: 232
		Properties70:  {
		}
		Shading: 84
	}
	Material: 3000, "Material::m3000", "" {
		Version: 102
		ShadingModel: "phong"
		Properties70:  {
			P: "DiffuseColor", "Color", "", "A", 1, 1, 1
		}
	}
	Texture: 4000, "Texture::t4000", "" {
		Type: "TextureVideoClip"
		FileName: "quad.png"
		RelativeFilename: "textures/quad.png"
	}
	Video: 5000, "Video::v5000", "Clip" {
		Type: "Clip"
		FileName: "quad.png"
		RelativeFilename: "textures/quad.png"
	}
}
Connections:  {
	C: "OO", 1000, 0
	C: "OO", 2000, 1000
	C: "OO", 3000, 1000
	C: "OP", 4000, 3000, "DiffuseColor"
	C: "OO", 5000, 4000
}
`;

describe("hidden formats default (§19.26.1)", () => {
  it("is meta, txt, url, xml in the store, the mock and the reset label text", async () => {
    const { mock } = await withMock();
    expect(DEFAULT_HIDDEN_FORMATS).toEqual(["meta", "txt", "url", "xml"]);
    expect((await mock.getAppState()).hiddenFormats).toEqual(["meta", "txt", "url", "xml"]);
    expect(`Reset to ${formatListText(DEFAULT_HIDDEN_FORMATS)}`).toBe("Reset to meta, txt, url, xml");
  });

  it("a TXT-only asset is hidden by default and found by naming txt", async () => {
    const { mock } = await withMock();
    const gen = (await mock.getAppState()).catalog!.generation;
    const names = async (rows: Uint32Array) => (await mock.getCards(gen, Array.from(rows))).cards.map((c) => c.name);
    expect(await names((await mock.search({ query: "readme_notes", filters: {} })).rows)).toEqual([]);
    const fc = await mock.facetCounts({ query: "readme_notes", filters: {} });
    expect([fc.total, fc.hiddenExcluded]).toEqual([0, 1]);
    expect(fc.groups.find((g) => g.name === "format")!.values).toEqual([{ value: "txt", count: 1 }]);
    expect(await names((await mock.search({ query: "readme_notes", filters: { formats: ["txt"] } })).rows)).toEqual(["readme_notes"]);
    const tax = (await mock.listTaxonomy()).formats as { name: string; hidden: boolean }[];
    expect(tax.find((f) => f.name === "txt")?.hidden).toBe(true);
  });
});
