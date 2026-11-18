// WP-66 unit tests: QA-6 fixes in the UI. Folder tree errors (D1), deferred and cached secondary
// requests (search latency), bounded names (D2).
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../api/backend";
import { createMockBackend } from "../api/mock";
import type { AppState, FolderListing } from "../api/types";
import { FacetsPanel } from "../components/FacetsPanel";
import { clipText, clipTitle, DISPLAY_MAX, TITLE_MAX } from "../lib/format";
import { useApp } from "../stores/appStore";
import { cardCache } from "../stores/cardCache";
import { RELATED_DELAY_MS, useDetail } from "../stores/detailStore";
import { useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { setBackend } from "./backendRef";
import { useTaxonomy } from "./taxonomy";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

beforeEach(() => {
  useSearch.getState().reset();
  useSelection.getState().reset();
  useDetail.getState().reset();
  useSearch.setState({ query: "", filters: {} });
});

describe("names on screen (D2)", () => {
  it("clips to 256 characters with an ellipsis and tooltips to 1 KB", () => {
    expect(clipText("short")).toBe("short");
    expect(clipText(null)).toBe("");
    const huge = "A".repeat(10 * 1024 * 1024);
    expect(clipText(huge)).toHaveLength(DISPLAY_MAX);
    expect(clipText(huge).endsWith("…")).toBe(true);
    expect(clipTitle(huge)).toHaveLength(TITLE_MAX);
    expect(clipText("x".repeat(DISPLAY_MAX))).toHaveLength(DISPLAY_MAX);
  });
  it("never splits a surrogate pair", () => {
    const s = "a".repeat(DISPLAY_MAX - 2) + "😀".repeat(10);
    const c = clipText(s);
    expect(c.length).toBeLessThanOrEqual(DISPLAY_MAX);
    expect(c.endsWith("…")).toBe(true);
    // No lone high surrogate before the ellipsis.
    const last = c.charCodeAt(c.length - 2);
    expect(last >= 0xd800 && last <= 0xdbff).toBe(false);
  });
});

// ---- components ----------------------------------------------------------------------------------

let root: Root | null = null;
let host: HTMLElement | null = null;

function mount(el: React.ReactElement): HTMLElement {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root!.render(el));
  return host;
}

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
});

function withCatalog(): void {
  const state = {
    version: "0",
    platform: "mock",
    catalog: { path: "/tmp/cat", assets: 3, packs: [{ pack: "big", title: "Big", commitToRepo: false, release: "1.0.0", assets: 3, available: true }] },
    setupNeeded: false,
    setupProblem: null,
    settings: {},
    jobs: [],
  } as unknown as AppState;
  useApp.setState({ ready: true, state });
}

describe("folder tree (D1)", () => {
  it("shows an error row with a retry instead of an unhandled rejection", async () => {
    withCatalog();
    let fail = true;
    const listFolders = vi.fn(async (pack: string): Promise<FolderListing> => {
      if (fail) throw { kind: "invalid", message: "max_assets must be 1..=200, got 500" };
      return { pack, folder: "", subfolders: [{ name: "Sprites", path: "Sprites", assets: 3 }], subfoldersTotal: 1, assets: [], assetsTotal: 0 } as unknown as FolderListing;
    });
    setBackend({ ...createMockBackend({ count: 10 }), listFolders });
    const el = mount(<FacetsPanel />);
    const expand = el.querySelector<HTMLButtonElement>("button[aria-label='Expand']")!;
    await act(async () => expand.click());
    await vi.waitFor(() => expect(el.querySelector("[role=alert]")?.textContent).toContain("Could not list folders"));
    expect(el.querySelector("[role=alert]")!.querySelector("[title]")!.getAttribute("title")).toContain("max_assets");

    fail = false;
    const retry = [...el.querySelectorAll("button")].find((b) => b.textContent === "Retry")!;
    await act(async () => retry.click());
    await vi.waitFor(() => expect(el.textContent).toContain("Sprites"));
    expect(el.querySelector("[role=alert]")).toBeNull();
    expect(listFolders).toHaveBeenCalledTimes(2);
  });
});

describe("taxonomy (latency)", () => {
  function Probe({ enabled }: { enabled: boolean }) {
    const t = useTaxonomy(enabled);
    return <span data-loaded={t ? "1" : "0"} />;
  }
  it("is not requested until a picker needs it", async () => {
    withCatalog();
    const mock = createMockBackend({ count: 10 });
    const listTaxonomy = vi.fn(mock.listTaxonomy);
    setBackend({ ...mock, listTaxonomy });
    const el = mount(<Probe enabled={false} />);
    await new Promise((r) => setTimeout(r, 20));
    expect(listTaxonomy).not.toHaveBeenCalled();
    act(() => root!.render(<Probe enabled />));
    await vi.waitFor(() => expect(el.querySelector("[data-loaded='1']")).not.toBeNull());
    expect(listTaxonomy).toHaveBeenCalledTimes(1);
  });
});

// ---- stores --------------------------------------------------------------------------------------

describe("search: first cards come with the results (latency)", () => {
  it("the first window of cards is in the cache when the results are applied", async () => {
    const mock = createMockBackend({ count: 500 });
    const getCards = vi.fn(mock.getCards);
    setBackend({ ...mock, getCards });
    useSearch.getState().setQuery("crate");
    await useSearch.getState().runNow();
    const rows = useSearch.getState().results;
    expect(rows.length).toBeGreaterThan(0);
    expect(cardCache.get(rows[0])).toBeDefined();
    expect(getCards).toHaveBeenCalledTimes(1);
    expect(getCards.mock.calls[0][1].length).toBe(Math.min(rows.length, 200));
  });

  it("facet counts are cached per generation, query and filters", async () => {
    const mock = createMockBackend({ count: 500 });
    const facetCounts = vi.fn(mock.facetCounts);
    setBackend({ ...mock, facetCounts });
    const run = async (q: string) => {
      useSearch.setState({ facets: null });
      useSearch.getState().setQuery(q);
      await useSearch.getState().runNow();
      await vi.waitFor(() => expect(useSearch.getState().facets).not.toBeNull());
    };
    await run("crate");
    await run("door");
    await run("crate");
    expect(facetCounts).toHaveBeenCalledTimes(2);
    mock.__bump(); // a new generation counts again
    await run("crate");
    expect(facetCounts).toHaveBeenCalledTimes(3);
  });

  it("a search superseded before its counts were sent never asks for them", async () => {
    const mock = createMockBackend({ count: 500 });
    const facetCounts = vi.fn(mock.facetCounts);
    setBackend({ ...mock, facetCounts });
    useSearch.getState().setQuery("crate");
    await useSearch.getState().runNow();
    useSearch.getState().setQuery("door");
    await useSearch.getState().runNow();
    await vi.waitFor(() => expect(useSearch.getState().facets).not.toBeNull());
    await new Promise((r) => setTimeout(r, 30));
    expect(facetCounts).toHaveBeenCalledTimes(1);
    expect(facetCounts.mock.calls[0][0].query).toBe("door");
  });
});

describe("detail panel requests (latency)", () => {
  async function ids(mock: Backend, n: number): Promise<string[]> {
    const r = await mock.search({ query: "", filters: {} });
    const c = await mock.getCards(r.generation, Array.from(r.rows.subarray(0, n)));
    return c.cards.map((x) => x.id);
  }

  it("a selection that moves on before the next frame never fetches the old view", async () => {
    const mock = createMockBackend({ count: 50 });
    const getAssetView = vi.fn(mock.getAssetView);
    setBackend({ ...mock, getAssetView });
    const [a, b] = await ids(mock, 2);
    useDetail.getState().show(a);
    useDetail.getState().show(b);
    await vi.waitFor(() => expect(useDetail.getState().view?.detail.id).toBe(b));
    expect(getAssetView.mock.calls.map((c) => c[0])).toEqual([b]);
  });

  it("related assets wait for the selection to rest, then come from a cache", async () => {
    const mock = createMockBackend({ count: 50 });
    const listRelated = vi.fn(mock.listRelated);
    setBackend({ ...mock, listRelated });
    const [a, b] = await ids(mock, 2);
    useDetail.getState().show(a);
    await vi.waitFor(() => expect(useDetail.getState().view?.detail.id).toBe(a));
    useDetail.getState().show(b); // before RELATED_DELAY_MS
    await vi.waitFor(() => expect(useDetail.getState().related?.id).toBe(b), { timeout: RELATED_DELAY_MS * 10 });
    expect(listRelated.mock.calls.map((c) => c[0])).toEqual([b]);

    useDetail.getState().show(a);
    await vi.waitFor(() => expect(useDetail.getState().related?.id).toBe(a), { timeout: RELATED_DELAY_MS * 10 });
    useDetail.getState().show(b);
    await vi.waitFor(() => expect(useDetail.getState().related?.id).toBe(b));
    expect(listRelated.mock.calls.map((c) => c[0])).toEqual([b, a]);
  });
});
