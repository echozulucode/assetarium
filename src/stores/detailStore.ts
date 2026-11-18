// The asset shown in the detail panel: `get_asset_view` for the selection's primary asset, with
// a small LRU so moving the cursor back and forth does not re-fetch.
//
// WP-66: the panel is secondary to the grid. A view is requested only after the frame that shows
// the selection (and, after a search, the first cards) has been produced; related assets only
// once the selection has rested for RELATED_DELAY_MS, so arrowing through cards or searching
// again does not queue `list_related` scans (400-675 ms at 250k assets in QA-6) behind the next
// search. Related results are cached per asset and mode until the catalog changes.
import { create } from "zustand";
import type { AssetId, AssetView, RelatedResponse } from "../api/types";
import { errorMessage } from "../api/errors";
import { backend } from "../app/backendRef";
import { afterPaint, Lru, sleep } from "../lib/schedule";

interface DetailStore {
  id: AssetId | null;
  view: AssetView | null;
  loading: boolean;
  error: string | null;
  related: RelatedResponse | null;
  relatedMode: RelatedResponse["mode"];
  relatedLoading: boolean;

  show(id: AssetId | null): void;
  setRelatedMode(mode: RelatedResponse["mode"]): void;
  /** The catalog changed (tag edit, job, update): drop cached views, re-fetch the shown one in
   *  place (the old view stays on screen until the new one arrives). */
  invalidate(): void;
  reset(): void;
}

const LRU = 24;
/** Wait after a view is shown before asking for its related assets. */
export const RELATED_DELAY_MS = 150;
const cache = new Map<AssetId, AssetView>();
const relatedCache = new Lru<string, RelatedResponse>(48);
let seq = 0;
let relSeq = 0;

export const useDetail = create<DetailStore>((set, get) => ({
  id: null,
  view: null,
  loading: false,
  error: null,
  related: null,
  relatedMode: "family",
  relatedLoading: false,

  show(id) {
    if (id === get().id && (get().view || get().loading)) return;
    const my = ++seq;
    if (id === null) {
      set({ id: null, view: null, loading: false, error: null, related: null });
      return;
    }
    const hit = cache.get(id);
    if (hit) {
      cache.delete(id);
      cache.set(id, hit);
      set({ id, view: hit, loading: false, error: null });
      void loadRelated(id, get().relatedMode);
      return;
    }
    // Keep the previous view on screen until the new one arrives (no flicker while arrowing).
    set({ id, loading: true, error: null });
    afterPaint()
      .then(() => {
        if (my !== seq) return null; // superseded before it was sent
        return backend().getAssetView(id);
      })
      .then((view) => {
        if (view === null) return;
        if (my !== seq) return;
        cache.set(id, view);
        if (cache.size > LRU) cache.delete(cache.keys().next().value!);
        set({ view, loading: false });
        void loadRelated(id, get().relatedMode);
      })
      .catch((e) => {
        if (my !== seq) return;
        set({ view: null, loading: false, error: errorMessage(e) });
      });
  },

  setRelatedMode(mode) {
    set({ relatedMode: mode });
    const id = get().id;
    if (id) void loadRelated(id, mode);
  },

  invalidate() {
    cache.clear();
    relatedCache.clear();
    const id = get().id;
    if (!id) return;
    const my = ++seq;
    backend()
      .getAssetView(id)
      .then((view) => {
        if (my !== seq) return;
        const cur = get().view;
        // Unchanged (most refreshes during a job): keep the same object, so the viewer, the
        // related list and the tag editor do not reload (WP-65 H1).
        if (cur && cur.detail.id === id && sameView(cur, view)) {
          cache.set(id, cur);
          if (get().loading || get().error) set({ loading: false, error: null });
          return;
        }
        cache.set(id, view);
        set({ view, loading: false, error: null });
        void loadRelated(id, get().relatedMode);
      })
      .catch(() => {
        /* keep the old view; the next selection re-fetches */
      });
  },

  reset() {
    seq++;
    relSeq++;
    cache.clear();
    relatedCache.clear();
    set({ id: null, view: null, loading: false, error: null, related: null });
  },
}));

/** Same content (the views are plain JSON from the backend). */
export function sameView(a: AssetView, b: AssetView): boolean {
  return a === b || JSON.stringify(a) === JSON.stringify(b);
}

async function loadRelated(id: AssetId, mode: RelatedResponse["mode"]): Promise<void> {
  const my = ++relSeq;
  const key = `${mode}|${id}`;
  const hit = relatedCache.get(key);
  if (hit) {
    useDetail.setState({ related: hit, relatedLoading: false });
    return;
  }
  // Drop the previous asset's list now, so a stale list never shows under a new asset.
  if (useDetail.getState().related?.id !== id) useDetail.setState({ related: null });
  useDetail.setState({ relatedLoading: true });
  await sleep(RELATED_DELAY_MS);
  await afterPaint();
  if (my !== relSeq) return; // another asset or mode came first: never sent
  try {
    const related = await backend().listRelated(id, mode, 12);
    relatedCache.set(key, related);
    if (my === relSeq) useDetail.setState({ related, relatedLoading: false });
  } catch {
    if (my === relSeq) useDetail.setState({ related: null, relatedLoading: false });
  }
}
