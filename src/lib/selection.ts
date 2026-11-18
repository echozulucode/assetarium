// Pure multi-selection logic for the gallery (Iconarium's, adapted). The selection is a set of
// asset IDs (stable across re-searches); anchor and focus are POSITIONS in the current result
// list (a result row number is only meaningful inside one generation). Ranges need the IDs of
// every position in them, so callers make sure those cards are loaded and pass `idAt`.
import type { AssetId } from "../api/types";

export interface SelectionState {
  selected: ReadonlySet<AssetId>;
  /** Fixed end of Shift ranges (position). */
  anchor: number | null;
  /** Keyboard cursor (position). */
  focus: number | null;
  /** The asset the detail panel shows. */
  primary: AssetId | null;
}

export type IdAt = (position: number) => AssetId | undefined;

export const EMPTY_SELECTION: SelectionState = { selected: new Set(), anchor: null, focus: null, primary: null };

export function rangeIds(idAt: IdAt, length: number, a: number, b: number): AssetId[] {
  const lo = Math.max(0, Math.min(a, b));
  const hi = Math.min(length - 1, Math.max(a, b));
  const out: AssetId[] = [];
  for (let i = lo; i <= hi; i++) {
    const id = idAt(i);
    if (id !== undefined) out.push(id);
  }
  return out;
}

export interface ClickModifiers {
  ctrl: boolean;
  shift: boolean;
}

/** Click / Ctrl+Click / Shift+Click / Ctrl+Shift+Click on the card at `pos`. */
export function clickSelect(state: SelectionState, length: number, idAt: IdAt, pos: number, mods: ClickModifiers): SelectionState {
  const id = idAt(pos);
  if (id === undefined || pos < 0 || pos >= length) return state;

  if (mods.shift && state.anchor !== null) {
    const selected = mods.ctrl ? new Set(state.selected) : new Set<AssetId>();
    for (const r of rangeIds(idAt, length, state.anchor, pos)) selected.add(r);
    return { selected, anchor: state.anchor, focus: pos, primary: id };
  }
  if (mods.ctrl) {
    const selected = new Set(state.selected);
    if (selected.has(id)) selected.delete(id);
    else selected.add(id);
    return { selected, anchor: pos, focus: pos, primary: selected.has(id) ? id : ([...selected].pop() ?? null) };
  }
  return { selected: new Set([id]), anchor: pos, focus: pos, primary: id };
}

/** Right-click: keep the selection if the card is in it, else select only it. */
export function contextSelect(state: SelectionState, idAt: IdAt, pos: number): SelectionState {
  const id = idAt(pos);
  if (id === undefined) return state;
  if (state.selected.has(id)) return { ...state, focus: pos, primary: id };
  return { selected: new Set([id]), anchor: pos, focus: pos, primary: id };
}

/** Select the first `cap` results (the UI never loads 250k cards just to select them). */
export function selectAll(state: SelectionState, length: number, idAt: IdAt, cap = 5000): SelectionState {
  const selected = new Set<AssetId>(rangeIds(idAt, Math.min(length, cap), 0, Math.min(length, cap) - 1));
  const focus = state.focus ?? (length ? 0 : null);
  return { selected, anchor: state.anchor ?? focus, focus, primary: state.primary ?? (focus !== null ? (idAt(focus) ?? null) : null) };
}

export function clearSelection(state: SelectionState): SelectionState {
  return { selected: new Set(), anchor: state.focus, focus: state.focus, primary: null };
}

export type MoveKey = "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown";

export function moveTarget(current: number, key: MoveKey, length: number, columns: number, pageRows: number): number {
  if (length === 0) return -1;
  if (current < 0) return key === "end" ? length - 1 : 0;
  const cols = Math.max(1, columns);
  let next = current;
  switch (key) {
    case "left":
      next = current - 1;
      break;
    case "right":
      next = current + 1;
      break;
    case "up":
      next = current - cols;
      if (next < 0) next = current;
      break;
    case "down":
      next = current + cols;
      if (next >= length) {
        const lastRow = Math.floor((length - 1) / cols);
        next = Math.floor(current / cols) < lastRow ? length - 1 : current;
      }
      break;
    case "home":
      next = 0;
      break;
    case "end":
      next = length - 1;
      break;
    case "pageup":
      next = Math.max(current - cols * Math.max(1, pageRows), current % cols);
      break;
    case "pagedown":
      next = Math.min(length - 1, current + cols * Math.max(1, pageRows));
      break;
  }
  return Math.max(0, Math.min(length - 1, next));
}

export interface MoveModifiers {
  shift: boolean;
  /** Ctrl+arrow moves the cursor without changing the selection. */
  ctrl: boolean;
}

export function moveSelection(state: SelectionState, length: number, idAt: IdAt, key: MoveKey, columns: number, pageRows: number, mods: MoveModifiers): SelectionState {
  const next = moveTarget(state.focus ?? -1, key, length, columns, pageRows);
  if (next < 0) return state;
  const id = idAt(next);
  if (mods.ctrl && !mods.shift) return { ...state, focus: next };
  if (id === undefined) return { ...state, focus: next };
  if (mods.shift) {
    const anchor = state.anchor ?? state.focus ?? next;
    return { selected: new Set(rangeIds(idAt, length, anchor, next)), anchor, focus: next, primary: id };
  }
  return { selected: new Set([id]), anchor: next, focus: next, primary: id };
}

/** Toggle the focused card (Ctrl+Space). */
export function toggleFocused(state: SelectionState, idAt: IdAt): SelectionState {
  if (state.focus === null) return state;
  const id = idAt(state.focus);
  if (id === undefined) return state;
  const selected = new Set(state.selected);
  if (selected.has(id)) selected.delete(id);
  else selected.add(id);
  return { selected, anchor: state.focus, focus: state.focus, primary: selected.has(id) ? id : ([...selected].pop() ?? null) };
}

/** IDs to drag when the pointer goes down on `id`. */
export function dragIds(state: SelectionState, id: AssetId): AssetId[] {
  return state.selected.has(id) ? [...state.selected] : [id];
}

/** After a re-search with the same query: keep IDs, drop positions (they belong to the old list). */
export function detachPositions(state: SelectionState): SelectionState {
  return { selected: state.selected, anchor: null, focus: null, primary: state.primary };
}
