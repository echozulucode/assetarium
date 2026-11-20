// Query + filters -> ranked rows (`search`) and facet counts (`facet_counts`). One in-flight
// result set at a time (sequence numbers drop late replies). A stale-generation reply from
// `get_cards` triggers exactly one re-search that keeps the scroll anchor by asset ID.
import { create } from "zustand";
import type { AssetCard, AssetId, FacetCounts, FilterSpec } from "../api/types";
import { isKind, normalizeError } from "../api/errors";
import { backend } from "../app/backendRef";
import { afterPaint, Lru } from "../lib/schedule";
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
  /** Grid scroll request after a re-search: the anchor asset moved from position `from` to `pos`
   *  (the grid scrolls by the rows it moved, keeping the offset inside the row). */
  scrollTo: { pos: number; from: number; tick: number } | null;

  setQuery(q: string): void;
  setFilters(f: FilterSpec): void;
  runNow(opts?: { keepScroll?: boolean }): Promise<void>;
  /** Throttled re-run after `catalog-changed`; keeps scroll and selection. */
  refresh(): void;
  /** A `get_cards` call answered `stale`: re-search once. */
  handleStale(): void;
  /** The hidden formats changed (§19.25.6): same generation, other rows and counts. Drops the
   *  cached facet counts and searches again, keeping the scroll position. */
  rerun(): void;
  reset(): void;
}

const DEBOUNCE_MS = 120;
const REFRESH_THROTTLE_MS = 350;
const ANCHOR_WINDOW = 250;
/** Cards fetched with a new result set before it is shown (one `get_cards` window). */
const FIRST_WINDOW = 200;

let seq = 0;
let facetSeq = 0;
let debounceTimer: ReturnType<typeof setTimeout> | null = null;
let refreshTimer: ReturnType<typeof setTimeout> | null = null;
let lastRefresh = 0;
let staleRun: Promise<void> | null = null;
let lastKey = "";
let anchorProbe: (() => ScrollAnchor | null) | null = null;
/** Facet counts per (generation, query, filters): going back to an earlier query is free. */
const facetCache = new Lru<string, FacetCounts>(32);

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
      // A refresh of the same query (catalog-changed, stale): fetch the cards around the anchor
      // in the new generation first, then swap results and cards in one step, so the grid keeps
      // showing the old cards instead of blanking while the new window loads (WP-65 H1).
      const old = get();
      let staged: { lo: number; hi: number; cards: AssetCard[] } | null = null;
      if (!keyChanged && opts?.keepScroll && old.loaded && res.generation !== old.generation && res.rows.length > 0) {
        const at = Math.min(anchor?.pos ?? 0, res.rows.length - 1);
        const lo = Math.max(0, at - ANCHOR_WINDOW);
        const hi = Math.min(res.rows.length, at + ANCHOR_WINDOW);
        try {
          const r = await backend().getCards(res.generation, Array.from(res.rows.subarray(lo, hi)), query);
          if (my !== seq) return;
          staged = { lo, hi, cards: r.cards };
        } catch {
          if (my !== seq) return;
          staged = null; // e.g. stale again: fall back to a plain reset
        }
      }
      // A new result set (another query or generation): fetch the first window of cards before
      // swapping, so the grid renders once with cards instead of placeholders first, and the
      // old cards stay on screen until then (WP-66; one render, layout and paint fewer).
      let first: AssetCard[] | null = null;
      if (!staged && res.rows.length > 0 && (res.generation !== cardCache.getGeneration() || query !== cardCache.getQuery())) {
        try {
          const r = await backend().getCards(res.generation, Array.from(res.rows.subarray(0, FIRST_WINDOW)), query);
          if (my !== seq) return;
          first = r.cards;
        } catch {
          if (my !== seq) return; // e.g. stale: the grid's own fetch reports it
        }
      }
      lastKey = key;
      let positions: { focus: number | null; anchor: number | null } | null = null;
      let moved: { pos: number; from: number } | null = null;
      if (staged) {
        const posOf = positionsById(res.rows, staged);
        const idAt = (p: number | null) => (p === null ? undefined : cardCache.get(old.results[p])?.id);
        const sel = useSelection.getState();
        const remap = (p: number | null) => {
          const id = idAt(p);
          return id === undefined ? null : (nearest(posOf.get(id), p!) ?? null);
        };
        positions = { focus: remap(sel.focus), anchor: remap(sel.anchor) };
        if (anchor) {
          const found = nearest(posOf.get(anchor.id), anchor.pos);
          if (found !== undefined && found !== anchor.pos) moved = { pos: found, from: anchor.pos };
        }
        cardCache.adopt(res.generation, query, staged.cards);
      } else if (first) cardCache.adopt(res.generation, query, first);
      else cardCache.reset(res.generation, query);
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
        scrollTo: moved ? { ...moved, tick: (s.scrollTo?.tick ?? 0) + 1 } : s.scrollTo,
      }));
      // Positions belong to the old list; a different query also drops the selection. A staged
      // refresh moves focus and range anchor with their assets instead.
      if (keyChanged) useSelection.getState().clear();
      if (positions) useSelection.setState(positions);
      else useSelection.getState().detachPositions();
      void loadFacets(my, res.generation, res.rows, query, filters);
      if (anchor && !staged) await restoreAnchor(anchor, res.generation, res.rows, query);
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

  rerun() {
    facetCache.clear();
    void get().runNow({ keepScroll: true });
  },

  reset() {
    seq++;
    facetSeq++;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (refreshTimer) clearTimeout(refreshTimer);
    debounceTimer = refreshTimer = null;
    staleRun = null;
    lastKey = "";
    facetCache.clear();
    cardCache.clear();
    set({ results: EMPTY, generation: -1, resultsQuery: "", version: get().version + 1, queryVersion: get().queryVersion + 1, error: null, loaded: false, searching: false, facets: null, scrollTo: null });
  },
}));

cardCache.onStale = () => useSearch.getState().handleStale();

async function loadFacets(searchSeq: number, generation: number, rows: Uint32Array, query: string, filters: FilterSpec): Promise<void> {
  const my = ++facetSeq;
  const key = `${generation}|${keyOf(query, filters)}`;
  const hit = facetCache.get(key);
  if (hit) {
    useSearch.setState({ facets: hit });
    return;
  }
  // Cards first (WP-66): wait until the grid has asked for its first cards, they have arrived
  // and the frame showing them is produced; only then compute the counts. A newer search in the
  // meantime means this one is never sent.
  const current = () => my === facetSeq && searchSeq === seq;
  await afterPaint();
  if (!current()) return;
  if (rows.length > 0 && cardCache.getGeneration() === generation) await cardCache.load(rows.subarray(0, 1));
  await afterPaint();
  if (!current()) return;
  try {
    const f = await backend().facetCounts({ query, filters });
    if (f.generation === generation) facetCache.set(key, f);
    if (my === facetSeq && searchSeq === seq) useSearch.setState({ facets: f });
  } catch (e) {
    if (!isKind(e, "invalid") && !isKind(e, "stale")) console.warn("facet_counts failed", e);
  }
}

/** Positions in `rows[lo, hi)` of each staged card's asset. */
function positionsById(rows: Uint32Array, staged: { lo: number; hi: number; cards: AssetCard[] }): Map<AssetId, number[]> {
  const byRow = new Map(staged.cards.map((c) => [c.row, c.id] as const));
  const out = new Map<AssetId, number[]>();
  for (let p = staged.lo; p < staged.hi; p++) {
    const id = byRow.get(rows[p]);
    if (id === undefined) continue;
    const list = out.get(id);
    if (list) list.push(p);
    else out.set(id, [p]);
  }
  return out;
}

/** The candidate closest to `pos`. */
function nearest(candidates: number[] | undefined, pos: number): number | undefined {
  let best: number | undefined;
  for (const p of candidates ?? []) if (best === undefined || Math.abs(p - pos) < Math.abs(best - pos)) best = p;
  return best;
}

/** Find the anchor asset near its old position in the new results and ask the grid to scroll by
 *  as many rows as it moved (nothing when it stayed: a no-op scroll would snap a partly visible row). */
export async function restoreAnchor(anchor: ScrollAnchor, generation: number, rows: Uint32Array, query: string): Promise<void> {
  if (rows.length === 0) return;
  const lo = Math.max(0, anchor.pos - ANCHOR_WINDOW);
  const hi = Math.min(rows.length, anchor.pos + ANCHOR_WINDOW);
  let pos = Math.min(anchor.pos, rows.length - 1);
  try {
    const res = await backend().getCards(generation, Array.from(rows.subarray(lo, hi)), query);
    // Prefer the match closest to the old position.
    const best = nearest(positionsById(rows, { lo, hi, cards: res.cards }).get(anchor.id), anchor.pos);
    if (best !== undefined) pos = best;
  } catch {
    /* keep the numeric position */
  }
  if (pos === anchor.pos) return;
  useSearch.setState((s) => ({ scrollTo: { pos, from: anchor.pos, tick: (s.scrollTo?.tick ?? 0) + 1 } }));
}
