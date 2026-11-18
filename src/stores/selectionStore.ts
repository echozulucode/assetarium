import { create } from "zustand";
import type { AssetId } from "../api/types";
import {
  EMPTY_SELECTION,
  clearSelection,
  clickSelect,
  contextSelect,
  detachPositions,
  moveSelection,
  moveTarget,
  selectAll,
  toggleFocused,
  type ClickModifiers,
  type IdAt,
  type MoveKey,
  type MoveModifiers,
  type SelectionState,
} from "../lib/selection";
import { cardCache } from "./cardCache";
import { useSearch } from "./searchStore";

interface SelectionStore extends SelectionState {
  /** Bumped when keyboard navigation wants the focused card scrolled into view. */
  revealTick: number;
  click(pos: number, mods: ClickModifiers): Promise<void>;
  context(pos: number): void;
  selectAll(): Promise<void>;
  clear(): void;
  move(key: MoveKey, columns: number, pageRows: number, mods: MoveModifiers): Promise<void>;
  toggleFocused(): void;
  detachPositions(): void;
  reset(): void;
  /** Selected IDs (selection order is not meaningful: the set is returned in insertion order). */
  ids(): AssetId[];
}

const MAX_RANGE = 5000;
const results = () => useSearch.getState().results;
const length = () => results().length;
const idAt: IdAt = (pos) => {
  const row = results()[pos];
  return row === undefined ? undefined : cardCache.get(row)?.id;
};
const pick = (s: SelectionState): SelectionState => ({ selected: s.selected, anchor: s.anchor, focus: s.focus, primary: s.primary });

/** Make sure the cards of positions [lo, hi] are loaded (ranges need their IDs). */
async function loadPositions(lo: number, hi: number): Promise<void> {
  const r = results();
  const a = Math.max(0, Math.min(lo, hi));
  // Ranges are capped: nobody selects 250k cards, and loading them would take 1,250 requests.
  const b = Math.min(r.length - 1, Math.max(lo, hi), a + MAX_RANGE - 1);
  if (b >= a) await cardCache.load(r.subarray(a, b + 1));
}

export const useSelection = create<SelectionStore>((set, get) => ({
  ...EMPTY_SELECTION,
  revealTick: 0,

  async click(pos, mods) {
    await loadPositions(pos, pos);
    if (mods.shift) {
      const anchor = get().anchor;
      if (anchor !== null) await loadPositions(anchor, pos);
    }
    set(pick(clickSelect(get(), length(), idAt, pos, mods)));
  },
  context(pos) {
    set(pick(contextSelect(get(), idAt, pos)));
  },
  async selectAll() {
    await loadPositions(0, Math.min(length(), 5000) - 1);
    set(pick(selectAll(get(), length(), idAt)));
  },
  clear() {
    set(pick(clearSelection(get())));
  },
  async move(key, columns, pageRows, mods) {
    const cur = get();
    const target = moveTarget(cur.focus ?? -1, key, length(), columns, pageRows);
    if (target < 0) return;
    // The target card (and, for Shift ranges, every card up to it) must be loaded to know its ID.
    await loadPositions(mods.shift ? (cur.anchor ?? cur.focus ?? target) : target, target);
    const s = get();
    set({ ...pick(moveSelection(s, length(), idAt, key, columns, pageRows, mods)), revealTick: s.revealTick + 1 });
  },
  toggleFocused() {
    set(pick(toggleFocused(get(), idAt)));
  },
  detachPositions() {
    const cur = get();
    if (cur.anchor === null && cur.focus === null) return;
    set(pick(detachPositions(cur)));
  },
  reset() {
    set({ ...EMPTY_SELECTION, selected: new Set(), revealTick: 0 });
  },
  ids() {
    return [...get().selected];
  },
}));
