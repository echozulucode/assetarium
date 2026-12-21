// WP-73 unit tests (contract v5 §19.25.8): the viewer badge shows the format of the asset's main
// file when the viewer names none (item 5), and `.meta` joins the default hidden formats in the UI
// (item 3: the store default, the dialog's Reset copy and the mock backend's default).
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { createMockBackend } from "../api/mock";
import { generateCatalog, SAMPLES_PACK } from "../api/mocklib/generate";
import type { AssetView } from "../api/types";
import { HiddenFormatsDialog } from "../components/HiddenFormatsDialog";
import { badgeFormat, ViewerSlot } from "../components/ViewerSlot";
import { useApp } from "../stores/appStore";
import { DEFAULT_HIDDEN_FORMATS, useHiddenFormats } from "../stores/hiddenFormats";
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

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
  document.body.innerHTML = "";
  useHiddenFormats.setState({ open: false, saving: false, error: null });
});

const COUNT = 60;

async function withMock() {
  const mock = createMockBackend({ count: COUNT, samples: true });
  setBackend(mock);
  await useApp.getState().init();
  return mock;
}

const sampleId = (name: string) => {
  const a = generateCatalog(COUNT, 7, true).assets.find((x) => x.pack === SAMPLES_PACK && x.name === name);
  if (!a) throw new Error(`no sample ${name}`);
  return a.id;
};

/** The badge's text in the top-left corner of the viewer frame. */
const badge = () => document.body.querySelector("[data-viewer-kind] > div.absolute > span")!.textContent!.trim();

/** A minimal view: `format` and `reps` as given, no viewer of its own (kind `none`). */
function viewWith(format: string | null, reps: string[], kind = "none", mainRel?: string): AssetView {
  return {
    detail: {
      id: "ast_test0001",
      handle: "t/test",
      name: "test",
      kind: "prop",
      media: "model",
      pack: "t",
      status: "active",
      firstSeen: "1.0.0",
      lastSeen: "1.0.0",
      reps: reps.map((f) => ({ format: f, path: `a/test.${f}`, hash: "b3:00" })),
      companions: {},
      tags: [],
      facets: {},
      kits: [],
    },
    viewer: {
      kind,
      format,
      main: mainRel ? { rel: mainRel, packPath: `t/${mainRel}`, size: 1 } : null,
      files: [],
      rig: null,
      clips: [],
      width: null,
      height: null,
      grid: null,
      durationMs: null,
      problem: null,
    },
    formats: reps,
    available: true,
  } as unknown as AssetView;
}

describe("viewer badge format (§19.25.8 item 5)", () => {
  it("uses the viewer's format when there is one", () => {
    expect(badgeFormat(viewWith("glb", ["glb", "fbx"]))).toBe("glb");
  });

  it("falls back to the asset's main file: its first representation, else the viewer's main file", () => {
    expect(badgeFormat(viewWith(null, ["fbx", "obj"]))).toBe("fbx");
    expect(badgeFormat(viewWith(null, [], "sheet", "Maps/Tiles.PNG"))).toBe("png");
    expect(badgeFormat(viewWith(null, [], "none", "Maps/noext"))).toBeNull();
    expect(badgeFormat(viewWith(null, []))).toBeNull();
  });

  it("a raster view (no viewer format) shows its file's format in the badge", async () => {
    await withMock();
    const view = await backend().getAssetView(sampleId("badge_shield"));
    expect(view.viewer.kind).toBe("raster");
    expect(view.viewer.format).toBeNull();
    mount(<ViewerSlot view={view} />);
    expect(badge()).toBe(`raster · ${view.detail.reps[0].format.toUpperCase()}`);
    expect(badge()).toBe("raster · SVG");
  });

  it("a view without a viewer shows the main file's format; with a format it is unchanged", async () => {
    await withMock();
    mount(<ViewerSlot view={viewWith(null, ["fbx"])} />);
    expect(badge()).toBe("prop · FBX");
    act(() => root!.render(<ViewerSlot view={viewWith(null, [])} />));
    expect(badge()).toBe("prop");
  });
});

describe("default hidden formats (§19.25.8 item 3, §19.26.1)", () => {
  it("are meta, txt, url and xml in the store and the mock backend", async () => {
    expect(DEFAULT_HIDDEN_FORMATS).toEqual(["meta", "txt", "url", "xml"]);
    const mock = await withMock();
    expect((await mock.getAppState()).hiddenFormats).toEqual(["meta", "txt", "url", "xml"]);
  });

  it("the dialog resets to meta, txt, url, xml", async () => {
    await withMock();
    useApp.setState({ state: { ...useApp.getState().state!, hiddenFormats: [] } });
    mount(<HiddenFormatsDialog />);
    act(() => useHiddenFormats.getState().openDialog());
    const reset = [...document.body.querySelectorAll("button")].find((b) => b.textContent?.startsWith("Reset to"));
    expect(reset?.textContent).toBe("Reset to meta, txt, url, xml");
    act(() => reset!.click());
    expect(document.body.querySelector("[data-testid=hidden-summary]")!.textContent).toBe("Hidden: meta, txt, url, xml");
  });
});

describe("3DS 8.3 texture alias in viewer.files (§19.25.8 item 1)", () => {
  it("maps the requested short name to the resolved file's packPath", async () => {
    const { tdsTextureResolver, EMPTY_TEXTURE_URL } = await import("../viewers/model/parsers");
    const PACK = "pack://localhost/";
    // What the app sends for a 3DS asking for BARREL~1.PNG: the file, then the name as asked.
    const files = [
      { rel: "Mesh/barrel_diffuse.png", packPath: "tx/Mesh/barrel_diffuse.png", size: 1 },
      { rel: "Mesh/BARREL~1.PNG", packPath: "tx/Mesh/barrel_diffuse.png", size: 1 },
    ];
    const unresolved: string[] = [];
    const resolve = tdsTextureResolver(files, (f) => PACK + f.packPath, PACK, unresolved);
    expect(resolve("BARREL~1.PNG")).toBe(PACK + "tx/Mesh/barrel_diffuse.png");
    expect(resolve("barrel~2.png")).toBe(EMPTY_TEXTURE_URL);
    expect(unresolved).toEqual(["barrel~2.png"]);
  });
});
