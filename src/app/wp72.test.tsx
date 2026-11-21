// WP-72U unit tests (contract v5 §19.25.4–§19.25.6): the raster viewer asks the `thumb` protocol for
// 1024 or 2048 (DPR 2) renders and never a `pack` URL for SVG/SWF/TMX/DXF/MAT; the MAT property
// table; the TSX sheet; the Format facet (alphabetical, hidden marks, choosing a hidden format shows
// its assets); the hidden note; the Hidden formats dialog round-trips setHiddenFormats; the detail
// panel's format chips; and the mock's format samples.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "../api/mock";
import { MOCK_MATERIALS } from "../api/mocklib/formats";
import { generateCatalog, SAMPLES_PACK } from "../api/mocklib/generate";
import type { AssetView, FacetCounts, ViewerSource } from "../api/types";
import { DetailPanel } from "../components/DetailPanel";
import { FacetsPanel } from "../components/FacetsPanel";
import { StatusBar } from "../components/StatusBar";
import { useApp } from "../stores/appStore";
import { useDetail } from "../stores/detailStore";
import { compareFormats, normalizeFormats, parseFormatList, useHiddenFormats } from "../stores/hiddenFormats";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { AssetViewer } from "../viewers/AssetViewer";
import { MaterialTable } from "../viewers/material/MaterialTable";
import { readUnityMat } from "../viewers/material/unitymat";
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
      await new Promise((r) => setTimeout(r, 10));
    });
  }
  if (cond()) return;
  throw new Error(`timed out waiting for ${what}`);
}

const $ = <T extends Element = HTMLElement>(sel: string): T | null => document.body.querySelector(sel) as T | null;
const $$ = (sel: string) => [...document.body.querySelectorAll<HTMLElement>(sel)];
const click = (el: Element | undefined | null) => act(() => (el as HTMLElement).click());

function typeInto(el: HTMLInputElement, value: string): void {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(el, value);
  act(() => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

let dpr = 1;
beforeEach(() => {
  dpr = 1;
  Object.defineProperty(window, "devicePixelRatio", { configurable: true, get: () => dpr });
  useHiddenFormats.setState({ open: false, saving: false, error: null });
});

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  act(() => {
    useSelection.getState().reset();
    useDetail.getState().reset();
    useSearch.getState().reset();
  });
  useSearch.setState({ query: "", filters: {} });
});

const COUNT = 60;

async function withMock() {
  const mock = createMockBackend({ count: COUNT, samples: true });
  const spies = {
    thumbnailUrl: vi.fn(mock.thumbnailUrl),
    packUrl: vi.fn(mock.packUrl),
    setHiddenFormats: vi.fn(mock.setHiddenFormats),
    facetCounts: vi.fn(mock.facetCounts),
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

// ---- raster viewer --------------------------------------------------------------------------------------

describe("raster viewer (§19.25.3–§19.25.5)", () => {
  it("asks the thumb protocol for the 1024 render at DPR 1 and 2048 at DPR 2, with the view's version", async () => {
    const { thumbnailUrl } = await withMock();
    const view = await viewOf("badge_shield");
    mount(<AssetViewer view={view} extras={null} />);
    expect($("[data-viewer=raster]")!.dataset.viewSize).toBe("1024");
    expect(thumbnailUrl).toHaveBeenCalledWith({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 1024);
    expect($<HTMLImageElement>("[data-testid=raster-image]")!.getAttribute("src")).toBe(thumbnailUrl.mock.results.at(-1)!.value);
    act(() => root!.unmount());

    dpr = 2;
    root = createRoot(host!);
    act(() => root!.render(<AssetViewer view={view} extras={null} />));
    expect($("[data-viewer=raster]")!.dataset.viewSize).toBe("2048");
    expect(thumbnailUrl).toHaveBeenLastCalledWith({ id: view.detail.id, thumbVersion: view.viewer.view!.version }, 2048);
  });

  it("never requests a pack URL for SVG, SWF, TMX, DXF or MAT; shows width × height when known", async () => {
    const { packUrl, thumbnailUrl } = await withMock();
    const cases: [string, string, string | null][] = [
      ["badge_shield", "svg", "64 × 64 px"],
      // intro_scene has a timeline since WP-76U (frames instead of the still: wp76.test.tsx)
      ["title_card", "swf", "550 × 400 px"],
      ["meadow_map", "tmx", "480 × 320 px"],
      ["floor_plan", "dxf", null],
      ["brick_wall_mat", "mat", null],
    ];
    for (const [name, ext, label] of cases) {
      const view = await viewOf(name);
      // the format comes from the representation (viewer.format is empty for raster)
      expect(view.viewer.kind, name).toBe("raster");
      expect(view.viewer.main, name).toBeNull();
      packUrl.mockClear();
      thumbnailUrl.mockClear();
      mount(<AssetViewer view={view} extras={null} />);
      expect(packUrl, name).not.toHaveBeenCalled();
      expect(thumbnailUrl, name).toHaveBeenCalledTimes(1);
      const srcs = $$("img").map((i) => i.getAttribute("src") ?? "");
      expect(srcs.length, name).toBe(1);
      expect(srcs.some((s) => s.toLowerCase().includes(`.${ext}`) || s.startsWith("data:image/svg")), name).toBe(false);
      expect(srcs[0].startsWith("data:image/png") || srcs[0].startsWith("blob:"), name).toBe(true);
      expect($("[data-viewer=raster]")!.dataset.format, name).toBe(ext);
      const readout = $("[data-testid=raster-readout]")!.textContent!;
      // jsdom never loads the image: the readout says it is rendering; the size label is still computed
      expect(readout, name).toBe("Rendering…");
      expect(view.viewer.view!.width ? `${view.viewer.view!.width} × ${view.viewer.view!.height} px` : null, name).toBe(label);
      act(() => root!.unmount());
      host!.remove();
    }
  });

  it("the MAT preview puts the property table below the viewer", async () => {
    await withMock();
    const view = await viewOf("brick_wall_mat");
    const extras = document.createElement("div");
    document.body.appendChild(extras);
    mount(<AssetViewer view={view} extras={extras} />);
    expect(extras.querySelector("[data-testid=material-table]")).not.toBeNull();
  });
});

// ---- MAT property table -----------------------------------------------------------------------------------

describe("MAT property table", () => {
  it("shows colours as swatches, floats, textures found / not found and the shader", () => {
    mount(<MaterialTable facts={MOCK_MATERIALS[0]} />);
    const color = $("[data-row=color][data-name=_Color]")!;
    expect(color.querySelector<HTMLElement>("[data-testid=swatch]")!.style.backgroundImage).toContain("rgb(242, 209, 199)");
    expect(color.textContent).toContain("0.95 0.82 0.78 1");
    expect($("[data-row=float][data-name=_Glossiness]")!.textContent).toContain("0.15");
    expect($("[data-row=texture][data-name=_MainTex]")!.dataset.found).toBe("1");
    expect($("[data-row=texture][data-name=_MainTex]")!.textContent).toContain("found");
    expect($("[data-row=texture][data-name=_BumpMap]")!.textContent).toContain("not found");
    expect($("[data-row=texture][data-name=_EmissionMap]")!.textContent).toContain("none");
    expect($("[data-row=shader]")!.textContent).toContain("0000000000000000f000000000000000");
    expect($("[data-row=shader]")!.textContent).toContain("fileID 46");
    expect($("[data-row=keywords]")!.textContent).toBe("keywords_NORMALMAP");
  });

  it("marks HDR colours and reads the cache envelope {facts, index}", () => {
    const facts = readUnityMat({ facts: MOCK_MATERIALS[2], index: {} })!;
    expect(facts.name).toBe("GlowCrystal");
    mount(<MaterialTable facts={facts} />);
    expect($("[data-row=color][data-name=_EmissionColor]")!.textContent).toContain("HDR");
  });

  it("treats names and values as untrusted data", () => {
    const facts = readUnityMat({
      name: "<img src=x onerror=alert(1)>",
      shader: { guid: "<script>" },
      keywords: ["<b>x</b>"],
      colors: [{ name: "<i>c</i>", r: "NaN", g: 1, b: 1, a: 1 }, "junk"],
      floats: [{ name: "f", value: Infinity }],
      textures: [{ name: "t", guid: "g", found: "yes" }],
    })!;
    mount(<MaterialTable facts={facts} />);
    expect($("img")).toBeNull();
    expect($("script")).toBeNull();
    expect($("[data-testid=material-table]")!.textContent).toContain("<img src=x onerror=alert(1)>");
    expect($("[data-row=color] [data-testid=swatch]")!.getAttribute("style")).toBeNull();
    expect($("[data-row=float]")!.textContent).toContain("?");
    expect($("[data-row=texture]")!.dataset.found).toBe("0");
    expect(readUnityMat("text")).toBeNull();
    expect(readUnityMat({ width: 3 })).toBeNull();
  });
});

// ---- mock format samples ------------------------------------------------------------------------------------

describe("mock format samples (§19.25.5)", () => {
  it("viewer sources: STL/3DS model (3DS textures in files), TSX sheet with grid, raster with view", async () => {
    await withMock();
    const v = async (n: string): Promise<ViewerSource> => (await viewOf(n)).viewer;
    const stl = await v("gear_bracket");
    expect([stl.kind, stl.format, stl.files.length]).toEqual(["model", "stl", 0]);
    const tds = await v("supply_crate");
    expect([tds.kind, tds.format]).toEqual(["model", "3ds"]);
    expect(tds.files.map((f) => f.rel)).toEqual(["models/3ds/prop/textures/crate_diffuse.png"]);
    const tsx = await v("meadow_tiles");
    expect([tsx.kind, tsx.grid?.tileW, tsx.grid?.cols, tsx.grid?.rows, tsx.main?.rel]).toEqual(["sheet", 16, 8, 6, "tiled/tileset/meadow_tiles.png"]);
    const missing = await v("cave_tiles");
    expect(missing.kind).toBe("none");
    expect(missing.problem).toMatch(/not in the current release/);
    for (const [n, w] of [["badge_shield", 64], ["intro_scene", 550], ["meadow_map", 480], ["floor_plan", undefined], ["brick_wall_mat", undefined]] as const) {
      const r = await v(n);
      expect(r.kind, n).toBe("raster");
      expect(r.format, n).toBeNull(); // as the backend sends it
      expect(r.view?.sizes, n).toEqual([1024, 2048]);
      expect(r.view?.width, n).toBe(w);
    }
  });

  it("generated STL and 3DS bytes come through packUrl; raster renders are PNGs of the asked size", async () => {
    const { mock } = await withMock();
    const stl = (await viewOf("gear_bracket")).viewer.main!;
    const bytes = async (u: string) => new Uint8Array(await (await fetch(u)).arrayBuffer());
    const b = await bytes(mock.packUrl(stl));
    expect(b.length - 84).toBe(50 * new DataView(b.buffer).getUint32(80, true)); // a binary STL
    const r = (await viewOf("intro_scene")).viewer.view!;
    const png = await bytes(mock.thumbnailUrl({ id: "x", thumbVersion: r.version }, 1024));
    expect([...png.subarray(1, 4)].map((c) => String.fromCharCode(c)).join("")).toBe("PNG");
    const dv = new DataView(png.buffer);
    expect([dv.getUint32(16), dv.getUint32(20)]).toEqual([1024, Math.round(1024 / (550 / 400))]);
  });

  it("hidden formats: url- and xml-only assets are left out unless their format is chosen", async () => {
    const { mock } = await withMock();
    const name = async (rows: Uint32Array) => (await mock.getCards((await mock.getAppState()).catalog!.generation, Array.from(rows))).cards.map((c) => c.name);
    const all = await mock.search({ query: "atlas", filters: {} });
    expect(await name(all.rows)).toEqual(["ui_atlas"]); // png + xml stays visible
    const fc = await mock.facetCounts({ query: "atlas", filters: {} });
    expect(fc.hiddenExcluded).toBe(2);
    expect(fc.hiddenFormats).toEqual(["meta", "txt", "url", "xml"]); // default since §19.25.8 item 3, txt since §19.26.1
    expect(fc.total).toBe(1);
    // fully hidden rows still count in the format group
    expect(fc.groups.find((g) => g.name === "format")!.values).toEqual([{ value: "png", count: 1 }, { value: "xml", count: 3 }]);
    const xml = await mock.search({ query: "atlas", filters: { formats: ["xml"] } });
    expect((await name(xml.rows)).sort()).toEqual(["fx_atlas_data", "ui_atlas", "ui_atlas_data"]);
    const fx = await mock.facetCounts({ query: "atlas", filters: { formats: ["xml"] } });
    expect([fx.hiddenFormats, fx.hiddenExcluded]).toEqual([["meta", "txt", "url"], 0]);
    expect((await mock.setHiddenFormats(["XML", "bad format", "Url", "url"])).sort()).toEqual(["url", "xml"]);
    expect(await mock.setHiddenFormats([])).toEqual([]);
    expect((await mock.facetCounts({ query: "atlas", filters: {} })).hiddenExcluded).toBe(0);
  });

  it("list_taxonomy lists formats alphabetically with hidden marks", async () => {
    const { mock } = await withMock();
    const formats = (await mock.listTaxonomy()).formats as { name: string; count: number; hidden: boolean }[];
    const names = formats.map((f) => f.name);
    expect(names).toEqual([...names].sort(compareFormats));
    expect(formats.filter((f) => f.hidden).map((f) => f.name)).toEqual(["txt", "url", "xml"]);
  });
});

// ---- Format facet, hidden note, dialog ------------------------------------------------------------------

describe("Format facet (§19.25.6)", () => {
  it("lists formats alphabetically (case-insensitive), not by count, and marks hidden ones", async () => {
    await withMock();
    const facets: FacetCounts = {
      generation: 1,
      total: 10,
      hiddenFormats: ["url", "xml"],
      hiddenExcluded: 3,
      groups: [{ name: "format", other: 0, values: [{ value: "png", count: 900 }, { value: "Glb", count: 500 }, { value: "xml", count: 3 }, { value: "3ds", count: 2 }, { value: "url", count: 1 }, { value: "fbx", count: 400 }] }],
    };
    useSearch.setState({ facets, filters: {} });
    mount(<FacetsPanel />);
    const rows = $$("aside[aria-label=Filters] section [role=checkbox]");
    expect(rows.map((r) => r.textContent!.replace(/hidden/, "").replace(/\d[\d,]*$/, "").trim())).toEqual(["3ds", "fbx", "Glb", "png", "url", "xml"]);
    expect(rows.filter((r) => r.dataset.hiddenFormat === "1").map((r) => r.textContent!.slice(0, 3))).toEqual(["url", "xml"]);
  });

  it("choosing a hidden format shows its assets", async () => {
    await withMock();
    useSearch.setState({ query: "atlas" });
    await act(async () => {
      await useSearch.getState().runNow();
    });
    expect(useSearch.getState().results.length).toBe(1);
    mount(<FacetsPanel />);
    await until(() => !!$("[data-hidden-format='1']"), "format facet with xml");
    const xml = $$("[role=checkbox]").find((r) => r.textContent!.startsWith("xml"))!;
    expect(xml.dataset.hiddenFormat).toBe("1");
    await act(async () => xml.click());
    await until(() => useSearch.getState().results.length === 3, "xml assets in the results");
    expect(useSearch.getState().filters.formats).toEqual(["xml"]);
  });

  it("the status bar notes hidden assets and opens the dialog from 'change'", async () => {
    await withMock();
    useSearch.setState({ query: "atlas" });
    mount(<StatusBar />);
    await act(async () => {
      await useSearch.getState().runNow();
    });
    await until(() => !!$("[data-testid=hidden-note]"), "hidden note");
    expect($("[data-testid=hidden-note]")!.textContent).toBe("·2 assets hidden (meta, txt, url, xml)—change");
    click([...$("[data-testid=hidden-note]")!.querySelectorAll("button")].find((b) => b.textContent === "change"));
    await until(() => !!$("[data-testid=hidden-formats-dialog]"), "dialog");
  });
});

describe("Hidden formats dialog", () => {
  it("round-trips setHiddenFormats: the normalized list goes back into the app state and the search runs again", async () => {
    const { setHiddenFormats, facetCounts } = await withMock();
    useSearch.setState({ query: "atlas" });
    mount(<StatusBar />);
    await act(async () => {
      await useSearch.getState().runNow();
    });
    await until(() => !!$("[data-testid=hidden-note]"), "hidden note");
    act(() => useHiddenFormats.getState().openDialog());
    await until(() => !!$("[data-format=xml]"), "format list");
    // the catalog's formats alphabetically, hidden ones checked
    const names = $$("[data-format]").map((l) => l.dataset.format!);
    expect(names).toEqual([...names].sort(compareFormats));
    expect($$("[data-format] input:checked").map((i) => i.closest<HTMLElement>("[data-format]")!.dataset.format)).toEqual(["meta", "txt", "url", "xml"]);

    click($("[aria-label='Hide meta']"));
    click($("[aria-label='Hide xml']"));
    const input = $<HTMLInputElement>("input[aria-label='Format to hide']")!;
    typeInto(input, "not a format!");
    click([...$$("button")].find((b) => b.textContent?.trim() === "Hide"));
    expect($("[role=alert]")!.textContent).toMatch(/Not a format ID/);
    typeInto(input, ".TXT, url");
    click([...$$("button")].find((b) => b.textContent?.trim() === "Hide"));
    expect($("[data-testid=hidden-summary]")!.textContent).toBe("Hidden: txt, url");

    const before = facetCounts.mock.calls.length;
    await act(async () => {
      [...$$("button")].find((b) => b.textContent === "Save")!.click();
    });
    await until(() => !$("[data-testid=hidden-formats-dialog]"), "dialog closed");
    expect(setHiddenFormats).toHaveBeenCalledWith(["txt", "url"]);
    expect(useApp.getState().state!.hiddenFormats).toEqual(["txt", "url"]);
    // Same generation, new rows and counts: the xml-only atlases are back, nothing matching is hidden.
    await until(() => facetCounts.mock.calls.length > before && useSearch.getState().facets?.hiddenExcluded === 0, "counts with xml shown");
    expect(useSearch.getState().results.length).toBe(3); // ui_atlas + both xml-only atlases
    expect(useSearch.getState().facets!.hiddenFormats).toEqual(["txt", "url"]);
    expect($("[data-testid=hidden-note]")).toBeNull();
  });

  it("Reset goes back to meta, txt, url, xml; Cancel sends nothing", async () => {
    const { setHiddenFormats } = await withMock();
    await act(async () => {
      await useApp.getState().refresh();
    });
    useApp.setState({ state: { ...useApp.getState().state!, hiddenFormats: [] } });
    mount(<StatusBar />);
    act(() => useHiddenFormats.getState().openDialog());
    await until(() => !!$("[data-testid=hidden-summary]"), "dialog");
    expect($("[data-testid=hidden-summary]")!.textContent).toBe("No format is hidden.");
    click([...$$("button")].find((b) => b.textContent === "Reset to meta, txt, url, xml"));
    expect($("[data-testid=hidden-summary]")!.textContent).toBe("Hidden: meta, txt, url, xml");
    click([...$$("button")].find((b) => b.textContent === "Cancel"));
    expect(setHiddenFormats).not.toHaveBeenCalled();
  });

  it("parses and normalizes typed formats", () => {
    expect(parseFormatList(" .URL, *.xml  txt;md ")).toEqual(["url", "xml", "txt", "md"]);
    expect(normalizeFormats(["XML", "url", "url", "-bad", "x".repeat(17), "ok_1"])).toEqual({ formats: ["ok_1", "url", "xml"], invalid: ["-bad", "x".repeat(17)] });
    expect(normalizeFormats(Array.from({ length: 70 }, (_, i) => `f${i}`)).formats).toHaveLength(64);
  });
});

// ---- detail panel ------------------------------------------------------------------------------------------

describe("detail panel format chips", () => {
  it("are alphabetical (case-insensitive) while the view keeps reps in preference order", async () => {
    const { mock } = await withMock();
    const a = generateCatalog(COUNT, 7, true).assets.find((x) => x.formats.length === 4)!;
    const view = await mock.getAssetView(a.id);
    view.detail.reps = [
      { format: "glb", path: "m/a.glb", hash: "b3:1" },
      { format: "OBJ", path: "m/a.obj", hash: "b3:2" },
      { format: "fbx", path: "m/a.fbx", hash: "b3:3" },
      { format: "gltf", path: "m/a.gltf", hash: "b3:4" },
    ];
    view.viewer = { ...view.viewer, kind: "none" };
    useUi.setState({ detailOpen: true });
    useSelection.setState({ selected: new Set([a.id]), primary: a.id });
    useDetail.setState({ id: a.id, view, loading: false, error: null });
    mount(<DetailPanel />);
    await until(() => $$("li[data-format]").length === 4, "files");
    expect($$("li[data-format]").map((l) => l.dataset.format)).toEqual(["fbx", "glb", "gltf", "OBJ"]);
    expect(view.detail.reps.map((r) => r.format)).toEqual(["glb", "OBJ", "fbx", "gltf"]);
  });
});
