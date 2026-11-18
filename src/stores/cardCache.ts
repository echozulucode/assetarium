// Card cache keyed by result ROW (valid inside one generation). Cards are fetched in windows of
// 200 rows via `get_cards`; each card component subscribes to its own row so filling a window
// re-renders only the affected cards. A `stale` reply (the index moved on) is reported once to the
// search store, which re-runs the search.
import { useSyncExternalStore } from "react";
import type { AssetCard } from "../api/types";
import { isKind } from "../api/errors";
import { backend } from "../app/backendRef";

export const WINDOW = 200;

class CardCache {
  private map = new Map<number, AssetCard>();
  private listeners = new Map<number, Set<() => void>>();
  private pending = new Map<number, Promise<void>>();
  /** Cards by asset ID, kept across generations (the detail panel needs `thumbVersion` for the selection). */
  private ids = new Map<string, AssetCard>();
  private generation = -1;
  private query = "";
  /** Set by the search store. */
  onStale: () => void = () => {};

  get(row: number): AssetCard | undefined {
    return this.map.get(row);
  }

  byId(id: string): AssetCard | undefined {
    return this.ids.get(id);
  }

  getGeneration(): number {
    return this.generation;
  }

  getQuery(): string {
    return this.query;
  }

  subscribe(row: number, cb: () => void): () => void {
    let set = this.listeners.get(row);
    if (!set) this.listeners.set(row, (set = new Set()));
    set.add(cb);
    return () => {
      set!.delete(cb);
      if (set!.size === 0) this.listeners.delete(row);
    };
  }

  /** New result set: cards of another generation or query are dropped (rows are reassigned across generations; `matchField` depends on the query). */
  reset(generation: number, query: string): void {
    if (generation === this.generation && query === this.query) return;
    this.query = query;
    this.generation = generation;
    this.map.clear();
    this.pending.clear();
    this.listeners.forEach((set) => set.forEach((cb) => cb()));
  }

  /** Switch to `generation` with cards already fetched for it, in one step: a same-query refresh
   *  never shows an empty window between the old cards and the new ones (WP-65 H1). */
  adopt(generation: number, query: string, cards: readonly AssetCard[]): void {
    this.query = query;
    this.generation = generation;
    this.map.clear();
    this.pending.clear();
    for (const c of cards) {
      this.map.set(c.row, c);
      this.remember(c);
    }
    this.listeners.forEach((set) => set.forEach((cb) => cb()));
  }

  private remember(c: AssetCard): void {
    this.ids.delete(c.id);
    this.ids.set(c.id, c);
    if (this.ids.size > 20000) this.ids.delete(this.ids.keys().next().value!);
  }

  /** Fetch the missing rows in windows of 200 (fire and forget). */
  ensure(rows: ArrayLike<number>): void {
    void this.load(rows);
  }

  /** Like `ensure`, resolved when every window has answered (or failed). */
  async load(rows: ArrayLike<number>): Promise<void> {
    const need: number[] = [];
    const waits: Promise<void>[] = [];
    for (let i = 0; i < rows.length; i++) {
      const r = rows[i];
      if (this.map.has(r)) continue;
      const p = this.pending.get(r);
      if (p) waits.push(p);
      else need.push(r);
    }
    for (let i = 0; i < need.length; i += WINDOW) waits.push(this.fetchWindow(need.slice(i, i + WINDOW)));
    await Promise.all(waits);
  }

  private fetchWindow(rows: number[]): Promise<void> {
    const gen = this.generation;
    const p = (async () => {
      try {
        const res = await backend().getCards(gen, rows, this.query);
        if (gen !== this.generation) return;
        for (const c of res.cards) {
          this.map.set(c.row, c);
          this.remember(c);
          this.listeners.get(c.row)?.forEach((cb) => cb());
        }
      } catch (e) {
        if (isKind(e, "stale")) {
          if (gen === this.generation) this.onStale();
        } else console.warn("get_cards failed", e);
      } finally {
        if (gen === this.generation) for (const r of rows) this.pending.delete(r);
      }
    })();
    for (const r of rows) this.pending.set(r, p);
    return p;
  }

  clear(): void {
    this.generation = -1;
    this.map.clear();
    this.pending.clear();
    this.listeners.forEach((set) => set.forEach((cb) => cb()));
  }
}

export const cardCache = new CardCache();

export function useCard(row: number | undefined): AssetCard | undefined {
  return useSyncExternalStore(
    (cb) => (row === undefined ? () => {} : cardCache.subscribe(row, cb)),
    () => (row === undefined ? undefined : cardCache.get(row)),
  );
}
