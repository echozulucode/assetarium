// WP-65 H1: a same-query refresh (catalog-changed during a job) keeps the old cards on screen until
// the new window has arrived, then swaps results and cards in one step; focus follows its asset and
// the grid scrolls only when the anchor asset moved. The detail panel keeps an unchanged view.
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../api/backend";
import type { AssetView } from "../api/types";
import { createMockBackend } from "../api/mock";
import { setBackend } from "../app/backendRef";
import { cardCache } from "./cardCache";
import { useDetail } from "./detailStore";
import { setAnchorProbe, useSearch } from "./searchStore";
import { useSelection } from "./selectionStore";

function deferred(): { promise: Promise<void>; release: () => void } {
  let release!: () => void;
  const promise = new Promise<void>((r) => (release = r));
  return { promise, release };
}

beforeEach(() => {
  useSearch.getState().reset();
  useSelection.getState().reset();
  useDetail.getState().reset();
  setAnchorProbe(null);
  useSearch.setState({ query: "", filters: {} });
});

describe("same-query refresh (H1)", () => {
  it("keeps the old cards until the new window arrives, then swaps in one step", async () => {
    const mock = createMockBackend({ count: 600 });
    let gate: ReturnType<typeof deferred> | null = null;
    const getCards = vi.fn(async (...a: Parameters<Backend["getCards"]>) => {
      if (gate) await gate.promise;
      return mock.getCards(...a);
    });
    setBackend({ ...mock, getCards });
    await useSearch.getState().runNow();
    const r1 = useSearch.getState().results;
    const g1 = useSearch.getState().generation;
    await cardCache.load(r1.subarray(0, 60));
    const before = cardCache.get(r1[10])!;
    await useSelection.getState().click(10, { ctrl: false, shift: false });
    setAnchorProbe(() => ({ pos: 8, id: cardCache.get(r1[8])!.id }));

    gate = deferred();
    mock.__bump();
    const run = useSearch.getState().runNow({ keepScroll: true });
    await vi.waitFor(() => expect(getCards).toHaveBeenCalledTimes(2));
    // The new window is in flight: the grid still has the old list and its cards.
    expect(useSearch.getState().results).toBe(r1);
    expect(useSearch.getState().generation).toBe(g1);
    expect(cardCache.get(r1[10])).toBe(before);
    expect(cardCache.getGeneration()).toBe(g1);

    gate.release();
    gate = null;
    await run;
    const s = useSearch.getState();
    expect(s.generation).toBe(g1 + 1);
    expect(cardCache.getGeneration()).toBe(g1 + 1);
    // Cards of the visible window are already there: no skeleton frame.
    for (let p = 0; p < 60; p++) expect(cardCache.get(s.results[p])).toBeDefined();
    expect(cardCache.get(s.results[10])!.id).toBe(before.id);
    // The anchor stayed: no scroll request (a no-op scroll would snap a partly visible row).
    expect(s.scrollTo).toBeNull();
    // Focus and selection follow their asset.
    expect(useSelection.getState().focus).toBe(10);
    expect(useSelection.getState().selected.has(before.id)).toBe(true);
  });

  it("scrolls by the rows the anchor moved", async () => {
    const mock = createMockBackend({ count: 600 });
    let shift = 0;
    const search = async (q: Parameters<Backend["search"]>[0]) => {
      const r = await mock.search(q);
      if (!shift) return r;
      const rows = new Uint32Array(r.rows.length);
      rows.set(r.rows.subarray(r.rows.length - shift), 0);
      rows.set(r.rows.subarray(0, r.rows.length - shift), shift);
      return { generation: r.generation, rows };
    };
    setBackend({ ...mock, search });
    await useSearch.getState().runNow();
    const r1 = useSearch.getState().results;
    await cardCache.load(r1.subarray(90, 110));
    setAnchorProbe(() => ({ pos: 100, id: cardCache.get(r1[100])!.id }));
    shift = 12;
    mock.__bump();
    await useSearch.getState().runNow({ keepScroll: true });
    expect(useSearch.getState().scrollTo).toMatchObject({ pos: 112, from: 100 });
  });
});

describe("detail panel refresh (H1)", () => {
  it("keeps an unchanged view object and reloads a changed one", async () => {
    const mock = createMockBackend({ count: 50 });
    let tweak = false;
    const getAssetView = vi.fn(async (id: string): Promise<AssetView> => {
      const v = structuredClone(await mock.getAssetView(id));
      if (tweak) v.detail.name = `${v.detail.name} (renamed)`;
      return v;
    });
    const listRelated = vi.fn(mock.listRelated);
    setBackend({ ...mock, getAssetView, listRelated });
    await useSearch.getState().runNow();
    await cardCache.load(useSearch.getState().results.subarray(0, 1));
    const id = cardCache.get(useSearch.getState().results[0])!.id;
    useDetail.getState().show(id);
    await vi.waitFor(() => expect(useDetail.getState().view?.detail.id).toBe(id));
    const v1 = useDetail.getState().view;
    await vi.waitFor(() => expect(listRelated).toHaveBeenCalledTimes(1));

    useDetail.getState().invalidate();
    await vi.waitFor(() => expect(getAssetView).toHaveBeenCalledTimes(2));
    await new Promise((r) => setTimeout(r, 10));
    expect(useDetail.getState().view).toBe(v1);
    expect(listRelated).toHaveBeenCalledTimes(1);

    tweak = true;
    useDetail.getState().invalidate();
    await vi.waitFor(() => expect(useDetail.getState().view?.detail.name).toMatch(/renamed/));
    // Related assets follow after RELATED_DELAY_MS (WP-66).
    await vi.waitFor(() => expect(listRelated).toHaveBeenCalledTimes(2));
  });
});
