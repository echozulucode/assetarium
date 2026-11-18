// Store behaviour against the real mock backend: a stale-generation reply triggers exactly one
// re-search, and the scroll anchor is restored by asset ID (not by position).
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../api/backend";
import { createMockBackend } from "../api/mock";
import { setBackend } from "../app/backendRef";
import { cardCache } from "./cardCache";
import { setAnchorProbe, useSearch } from "./searchStore";
import { useSelection } from "./selectionStore";

type TestBackend = Backend & { __bump(): void };

function setup(): { mock: TestBackend; wrapped: Backend; search: ReturnType<typeof vi.fn>; shift: { by: number } } {
  const mock = createMockBackend({ count: 1000 }) as TestBackend;
  const shift = { by: 0 };
  const search = vi.fn(async (q: Parameters<Backend["search"]>[0]) => {
    const r = await mock.search(q);
    if (!shift.by) return r;
    // Simulate rows inserted in front of the anchor: everything moves down by `by` positions.
    const rows = new Uint32Array(r.rows.length);
    rows.set(r.rows.subarray(r.rows.length - shift.by), 0);
    rows.set(r.rows.subarray(0, r.rows.length - shift.by), shift.by);
    return { generation: r.generation, rows };
  });
  const wrapped: Backend = { ...mock, search };
  setBackend(wrapped);
  return { mock, wrapped, search, shift };
}

beforeEach(() => {
  useSearch.getState().reset();
  useSelection.getState().reset();
  setAnchorProbe(null);
  useSearch.setState({ query: "", filters: {} });
});

describe("search store", () => {
  it("runs a search, loads facets, and fills cards by row", async () => {
    setup();
    await useSearch.getState().runNow();
    const s = useSearch.getState();
    expect(s.loaded).toBe(true);
    expect(s.results.length).toBeGreaterThan(900); // empty query lists every active asset (~1% are removed)
    expect(s.results.length).toBeLessThan(1000);
    await vi.waitFor(() => expect(useSearch.getState().facets?.total).toBe(s.results.length));
    await cardCache.load(s.results.subarray(0, 50));
    expect(cardCache.get(s.results[0])?.row).toBe(s.results[0]);
  });

  it("a bad regex sets an inline error and keeps the previous results", async () => {
    setup();
    await useSearch.getState().runNow();
    const before = useSearch.getState().results;
    useSearch.setState({ query: "re:(" });
    await useSearch.getState().runNow();
    expect(useSearch.getState().error).toMatch(/invalid regex/);
    expect(useSearch.getState().results).toBe(before);
  });

  it("a stale get_cards reply triggers exactly one re-search", async () => {
    const { mock, search } = setup();
    await useSearch.getState().runNow();
    expect(search).toHaveBeenCalledTimes(1);
    const oldGen = useSearch.getState().generation;
    mock.__bump(); // the index moved on; the UI has not heard yet

    const r = useSearch.getState().results;
    // Three windows in flight at once, all answered `stale`.
    cardCache.ensure(r.subarray(0, 200));
    cardCache.ensure(r.subarray(200, 400));
    cardCache.ensure(r.subarray(400, 600));
    await vi.waitFor(() => expect(useSearch.getState().generation).toBe(oldGen + 1));
    await vi.waitFor(() => expect(useSearch.getState().searching).toBe(false));
    expect(search).toHaveBeenCalledTimes(2);

    // The new generation serves the cards.
    await cardCache.load(useSearch.getState().results.subarray(0, 10));
    expect(cardCache.get(useSearch.getState().results[0])).toBeDefined();
  });

  it("keeps the scroll anchor by asset id when rows move", async () => {
    const { mock, shift } = setup();
    await useSearch.getState().runNow();
    const r1 = useSearch.getState().results;
    await cardCache.load(r1.subarray(250, 350));
    const anchorId = cardCache.get(r1[300])!.id;
    setAnchorProbe(() => ({ pos: 300, id: anchorId }));

    shift.by = 7;
    mock.__bump();
    await useSearch.getState().runNow({ keepScroll: true });
    expect(useSearch.getState().scrollTo).toMatchObject({ pos: 307, from: 300 });

    // The asset itself is at 307 in the new list.
    const r2 = useSearch.getState().results;
    await cardCache.load(r2.subarray(307, 308));
    expect(cardCache.get(r2[307])?.id).toBe(anchorId);
  });

  it("keeps the numeric position (no scroll request) when the anchor asset is gone", async () => {
    const { mock } = setup();
    await useSearch.getState().runNow();
    setAnchorProbe(() => ({ pos: 40, id: "ast_GONE0000" }));
    mock.__bump();
    await useSearch.getState().runNow({ keepScroll: true });
    expect(useSearch.getState().scrollTo).toBeNull();
  });

  it("a new query scrolls to top and clears the selection; a refresh keeps the selection", async () => {
    const { mock } = setup();
    await useSearch.getState().runNow();
    const r = useSearch.getState().results;
    await cardCache.load(r.subarray(0, 20));
    await useSelection.getState().click(2, { ctrl: false, shift: false });
    await useSelection.getState().click(5, { ctrl: true, shift: false });
    expect(useSelection.getState().selected.size).toBe(2);
    const qv = useSearch.getState().queryVersion;

    mock.__bump();
    await useSearch.getState().runNow({ keepScroll: true });
    expect(useSearch.getState().queryVersion).toBe(qv);
    expect(useSelection.getState().selected.size).toBe(2);
    expect(useSelection.getState().focus).toBe(5); // focus follows its asset into the new list (WP-65)

    useSearch.setState({ query: "crate" });
    await useSearch.getState().runNow();
    expect(useSearch.getState().queryVersion).toBe(qv + 1);
    expect(useSelection.getState().selected.size).toBe(0);
  });
});

describe("selection store", () => {
  it("shift+click loads the cards in the range before selecting", async () => {
    setup();
    await useSearch.getState().runNow();
    await useSelection.getState().click(10, { ctrl: false, shift: false });
    await useSelection.getState().click(430, { ctrl: false, shift: true }); // 400+ cards not loaded yet
    expect(useSelection.getState().selected.size).toBe(421);
    expect(useSelection.getState().primary).toBe(cardCache.get(useSearch.getState().results[430])!.id);
  });

  it("keyboard End loads the target card", async () => {
    setup();
    await useSearch.getState().runNow();
    await useSelection.getState().move("end", 6, 4, { shift: false, ctrl: false });
    const s = useSelection.getState();
    expect(s.focus).toBe(useSearch.getState().results.length - 1);
    expect(s.selected.size).toBe(1);
  });
});
