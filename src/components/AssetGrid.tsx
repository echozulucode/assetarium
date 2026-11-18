import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { backend } from "../app/backendRef";
import { gridRef } from "../app/focus";
import { useElementSize } from "../hooks/useElementSize";
import { useGalleryKeyboard } from "../hooks/useGalleryKeyboard";
import { clampCell, computeGrid, pageRows as computePageRows, rowCount, rowOfIndex, rowsToIndexRange } from "../lib/gridMath";
import { viewportLists } from "../lib/viewport";
import { useApp } from "../stores/appStore";
import { cardCache } from "../stores/cardCache";
import { useDetail } from "../stores/detailStore";
import { setAnchorProbe, useSearch } from "../stores/searchStore";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { AssetCard } from "./AssetCard";

const OVERSCAN_ROWS = 3;
/** Rows beyond the mounted ones whose cards are prefetched. */
const PREFETCH_ROWS = 6;
const VIEWPORT_DEBOUNCE_MS = 120;

export function AssetGrid() {
  const scrollRef = useRef<HTMLDivElement>(null);
  const { width, height } = useElementSize(scrollRef);
  const results = useSearch((s) => s.results);
  const version = useSearch((s) => s.version);
  const queryVersion = useSearch((s) => s.queryVersion);
  const scrollTo = useSearch((s) => s.scrollTo);
  const cellSize = useApp((s) => s.settings?.cellSize ?? 160);
  const layout = useMemo(() => computeGrid(width || 800, clampCell(cellSize)), [width, cellSize]);
  const rows = rowCount(results.length, layout.columns);

  const virtualizer = useVirtualizer({
    count: rows,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => layout.rowHeight,
    overscan: OVERSCAN_ROWS,
    paddingStart: layout.padding,
    paddingEnd: layout.padding + 48,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [layout.rowHeight, virtualizer]);

  // A new query goes back to the top; a refresh of the same query keeps the scroll position.
  // Already at the top (the usual case): no scrollTo, which would force a layout before the
  // first cards are painted (WP-66).
  useEffect(() => {
    if ((virtualizer.scrollOffset ?? 0) > 0) scrollRef.current?.scrollTo({ top: 0 });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [queryVersion]);

  const items = virtualizer.getVirtualItems();
  const firstRow = items.length ? items[0].index : 0;
  const lastRow = items.length ? items[items.length - 1].index : -1;

  // Fetch cards for the mounted rows plus a prefetch margin (windows of 200 rows).
  useEffect(() => {
    const [s, e] = rowsToIndexRange(Math.max(0, firstRow - PREFETCH_ROWS), lastRow + PREFETCH_ROWS, layout.columns, results.length);
    if (e > s) cardCache.ensure(results.subarray(s, e));
  }, [firstRow, lastRow, layout.columns, results, version]);

  // The first fully visible card is the scroll anchor kept across a re-search (by asset ID).
  useEffect(() => {
    setAnchorProbe(() => {
      const top = Math.max(0, virtualizer.scrollOffset ?? 0);
      const rowIdx = Math.max(0, Math.ceil((top - layout.padding) / layout.rowHeight));
      const pos = Math.min(results.length - 1, rowIdx * layout.columns);
      const card = pos >= 0 ? cardCache.get(results[pos]) : undefined;
      return card ? { pos, id: card.id } : null;
    });
    return () => setAnchorProbe(null);
  }, [virtualizer, layout, results]);

  // The anchor asset moved in a refreshed result list: scroll by the rows it moved, so the view
  // keeps its offset inside the row (no snap), before the new list is painted.
  useLayoutEffect(() => {
    if (!scrollTo || !scrollRef.current) return;
    const rows = rowOfIndex(scrollTo.pos, layout.columns) - rowOfIndex(scrollTo.from, layout.columns);
    if (rows !== 0) scrollRef.current.scrollTop += rows * layout.rowHeight;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scrollTo?.tick]);

  // Tell the backend what is visible (P0) and nearby (P1) so it renders those thumbnails first.
  // The asset in the detail panel counts as visible: its 512 px thumbnail is on screen (L2).
  const scrollTop = virtualizer.scrollOffset ?? 0;
  const shownId = useDetail((s) => s.id);
  useEffect(() => {
    const t = setTimeout(() => {
      if (results.length === 0) return;
      const rh = layout.rowHeight;
      const vFirst = Math.max(0, Math.floor((scrollTop - layout.padding) / rh));
      const vLast = Math.max(vFirst, Math.floor((scrollTop + height - layout.padding) / rh));
      const span = vLast - vFirst + 1;
      const [vs, ve] = rowsToIndexRange(vFirst, vLast, layout.columns, results.length);
      const [ns, ne] = rowsToIndexRange(Math.max(0, vFirst - span), vLast + span, layout.columns, results.length);
      const idsOf = (a: number, b: number) => {
        const out: string[] = [];
        for (let i = a; i < b; i++) {
          const c = cardCache.get(results[i]);
          if (c) out.push(c.id);
        }
        return out;
      };
      const { visible, nearby } = viewportLists(idsOf(vs, ve), [...idsOf(ns, vs), ...idsOf(ve, ne)], shownId);
      backend()
        .setViewport(visible, nearby)
        .catch(() => {});
    }, VIEWPORT_DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [scrollTop, height, layout, results, version, shownId]);

  // Keyboard focus -> scroll into view.
  const revealTick = useSelection((s) => s.revealTick);
  const geometry = useRef({ layout, height });
  geometry.current = { layout, height };
  useEffect(() => {
    if (revealTick === 0) return;
    const focus = useSelection.getState().focus;
    if (focus === null) return;
    const { layout, height } = geometry.current;
    const row = rowOfIndex(focus, layout.columns);
    // A card that is fully in view needs no scroll (WP-66: Enter in the search box focuses the
    // first card; scrolling to it cost a forced layout per search).
    const top = layout.padding + row * layout.rowHeight;
    const offset = virtualizer.scrollOffset ?? 0;
    if (height > 0 && top >= offset && top + layout.cardHeight <= offset + height) return;
    virtualizer.scrollToIndex(row, { align: "auto" });
  }, [revealTick, virtualizer]);

  const openMenuForFocus = useCallback(() => {
    const sel = useSelection.getState();
    const pos = sel.focus;
    if (pos === null) return;
    const card = cardCache.get(useSearch.getState().results[pos]);
    if (!card) return;
    if (!sel.selected.has(card.id)) sel.context(pos);
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-pos="${pos}"]`);
    const r = el?.getBoundingClientRect();
    useUi.getState().openAssetMenu({ x: r ? r.left + r.width / 2 : 200, y: r ? r.top + r.height / 2 : 200, ids: useSelection.getState().ids(), primary: card.id });
  }, []);

  useGalleryKeyboard({ columns: layout.columns, pageRows: computePageRows(height, layout.rowHeight), openMenuForFocus });

  const setRefs = useCallback((el: HTMLDivElement | null) => {
    scrollRef.current = el;
    gridRef.current = el;
  }, []);

  const onBackgroundClick = (e: React.MouseEvent) => {
    if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.gridRow !== undefined) {
      if (!e.ctrlKey && !e.shiftKey) useSelection.getState().clear();
    }
  };

  return (
    <div
      ref={setRefs}
      role="grid"
      aria-label="Assets"
      aria-rowcount={rows}
      aria-multiselectable
      tabIndex={0}
      data-results-version={version}
      data-columns={layout.columns}
      onClick={onBackgroundClick}
      onContextMenu={(e) => e.preventDefault()}
      className="scroll-quiet relative h-full overflow-y-auto overflow-x-hidden outline-none"
      style={{ contain: "strict" }}
    >
      <div style={{ height: virtualizer.getTotalSize(), position: "relative", width: "100%" }} data-grid-row="">
        {items.map((row) => {
          const start = row.index * layout.columns;
          const end = Math.min(results.length, start + layout.columns);
          const cells = [];
          for (let i = start; i < end; i++) cells.push(<AssetCard key={results[i]} pos={i} row={results[i]} layout={layout} />);
          return (
            <div
              key={row.key}
              role="row"
              aria-rowindex={row.index + 1}
              data-grid-row=""
              className="absolute left-0 flex"
              style={{ top: 0, transform: `translateY(${row.start}px)`, height: layout.cardHeight, paddingLeft: layout.padding, gap: layout.gap, width: "100%" }}
            >
              {cells}
            </div>
          );
        })}
      </div>
    </div>
  );
}
