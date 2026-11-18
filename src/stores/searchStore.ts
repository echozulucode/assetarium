// Query + filters -> ranked rows (`search`) and facet counts (`facet_counts`). One in-flight
// result set at a time (sequence numbers drop late replies). A stale-generation reply from
// `get_cards` triggers exactly one re-search that keeps the scroll anchor by asset ID.
import { create } from "zustand";
import type { AssetId, FacetCounts, FilterSpec } from "../api/types";
import { isKind, normalizeError } from "../api/errors";
import { backend } from "../app/backendRef";
import { cardCache } from "./cardCache";
import { useSelection } from "./selectionStore";
import { toast } from "./uiStore";

export interface ScrollAnchor {
  /** Position in the result list of the first visible card. */
  pos: number;
  id: AssetId;
}

interface SearchState {
  query: string;
  filters: FilterSpec;
  /** The query/filters that produced `results`. */
  resultsQuery: string;
  results: Uint32Array;
  generation: number;
  /** Bumped on every applied result set. */
  version: number;
  /** Bumped only when the results came from a different query or filters (grid scrolls to top). */
  queryVersion: number;
  searching: boolean;
  error: string | null;
  lastMs: number | null;
  loaded: boolean;
  facets: FacetCounts | null;
  /** Grid scroll request after a re-search that kept the anchor. */
  scrollTo: { pos: number; tick: number } | null;

  setQuery(q: string): void;
  setFilters(f: FilterSpec): void;
  runNow(opts?: { keepScroll?: boolean }): Promise<void>;
  /** Throttled re-run after `catalog-changed`; keeps scroll and selection. */
  refresh(): void;
  /** A `get_cards` call answered `stale`: re-search once. */
  handleStale(): void;
  reset(): void;
}

const DEBOUNCE_MS = 120;
const REFRESH_THROTTLE_MS = 350;
const ANCHOR_WINDOW = 250;

let seq = 0;
let facetSeq = 0;
let debounceTimer: ReturnType<typeof setTimeout> | null = null;
let refreshTimer: ReturnType<typeof setTimeout> | null = null;
let lastRefresh = 0;
let staleRun: Promise<void> | null = null;
let lastKey = "";
let anchorProbe: (() => ScrollAnchor | null) | null = null;

/** The grid registers how to read the first visible card. */
export function setAnchorProbe(fn: (() => ScrollAnchor | null) | null): void {
  anchorProbe = fn;
}

const EMPTY = new Uint32Array(0);
const keyOf = (q: string, f: FilterSpec) => JSON.stringify([q.trim(), f]);

export const useSearch = create<SearchState>((set, get) => ({
  query: "",
  filters: {},
  resultsQuery: "",
  results: EMPTY,
  generation: -1,
  version: 0,
  queryVersion: 0,
  searching: false,
  error: null,
  lastMs: null,
  loaded: false,
  facets: null,
  scrollTo: null,

  setQuery(q) {
    set({ query: q });
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      void get().runNow();
    }, DEBOUNCE_MS);
  },

  setFilters(f) {
    set({ filters: f });
    void get().runNow();
  },

  async runNow(opts) {
    if (debounceTimer) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
    }
    const my = ++seq;
    const { query, filters } = get();
    const anchor = opts?.keepScroll ? (anchorProbe?.() ?? null) : null;
    set({ searching: true });
    const t0 = performance.now();
    try {
      const res = await backend().search({ query, filters });
      if (my !== seq) return;
      const key = keyOf(query, filters);
      const keyChanged = key !== lastKey;
      lastKey = key;
      cardCache.reset(res.generation, query);
      set((s) => ({
        results: res.rows,
        generation: res.generation,
        resultsQuery: query,
        version: s.version + 1,
        queryVersion: keyChanged ? s.queryVersion + 1 : s.queryVersion,
        searching: false,
        error: null,
        lastMs: performance.now() - t0,
        loaded: true,
      }));
      // Positions belong to the old list; a different query also drops the selection.
      if (keyChanged) useSelection.getState().clear();
      useSelection.getState().detachPositions();
      void loadFacets(my, query, filters);
      if (anchor) await restoreAnchor(anchor, res.generation, res.rows, query);
    } catch (e) {
      if (my !== seq) return;
      const err = normalizeError(e);
      if (err.kind === "invalid") set({ searching: false, error: err.message });
      else if (err.kind === "no_catalog") set({ searching: false });
      else {
        set({ searching: false });
        toast.error("Search failed", err.message);
      }
    }
  },

  refresh() {
    if (refreshTimer) return;
    const wait = Math.max(0, REFRESH_THROTTLE_MS - (performance.now() - lastRefresh));
    refreshTimer = setTimeout(() => {
      refreshTimer = null;
      lastRefresh = performance.now();
      if (!debounceTimer) void get().runNow({ keepScroll: true });
    }, wait);
  },

  handleStale() {
    if (staleRun) return;
    staleRun = get()
      .runNow({ keepScroll: true })
      .finally(() => {
        staleRun = null;
      });
  },

  reset() {
    seq++;
    facetSeq++;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (refreshTimer) clearTimeout(refreshTimer);
    debounceTimer = refreshTimer = null;
    staleRun = null;
    lastKey = "";
    cardCache.clear();
    set({ results: EMPTY, generation: -1, resultsQuery: "", version: get().version + 1, queryVersion: get().queryVersion + 1, error: null, loaded: false, searching: false, facets: null, scrollTo: null });
  },
}));

cardCache.onStale = () => useSearch.getState().handleStale();

async function loadFacets(searchSeq: number, query: string, filters: FilterSpec): Promise<void> {
  const my = ++facetSeq;
  // Cards first: counts are computed after the gallery has painted.
  await new Promise<void>((r) => (typeof requestAnimationFrame === "function" ? requestAnimationFrame(() => setTimeout(r, 0)) : setTimeout(r, 0)));
  if (my !== facetSeq) return;
  try {
    const f = await backend().facetCounts({ query, filters });
    if (my === facetSeq && searchSeq === seq) useSearch.setState({ facets: f });
  } catch (e) {
    if (!isKind(e, "invalid") && !isKind(e, "stale")) console.warn("facet_counts failed", e);
  }
}

/** Find the anchor asset near its old position in the new results and ask the grid to scroll to it. */
export async function restoreAnchor(anchor: ScrollAnchor, generation: number, rows: Uint32Array, query: string): Promise<void> {
  if (rows.length === 0) return;
  const lo = Math.max(0, anchor.pos - ANCHOR_WINDOW);
  const hi = Math.min(rows.length, anchor.pos + ANCHOR_WINDOW);
  let pos = Math.min(anchor.pos, rows.length - 1);
  try {
    const res = await backend().getCards(generation, Array.from(rows.subarray(lo, hi)), query);
    const byRow = new Map(res.cards.map((c) => [c.row, c.id] as const));
    // Prefer the match closest to the old position.
    let best = -1;
    for (let p = lo; p < hi; p++) {
      if (byRow.get(rows[p]) === anchor.id && (best < 0 || Math.abs(p - anchor.pos) < Math.abs(best - anchor.pos))) best = p;
    }
    if (best >= 0) pos = best;
  } catch {
    /* keep the numeric position */
  }
  useSearch.setState((s) => ({ scrollTo: { pos, tick: (s.scrollTo?.tick ?? 0) + 1 } }));
}
