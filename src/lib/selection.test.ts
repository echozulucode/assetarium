import { describe, expect, it } from "vitest";
import { EMPTY_SELECTION, clearSelection, clickSelect, contextSelect, dragIds, moveSelection, moveTarget, selectAll, toggleFocused, type IdAt } from "./selection";

const ids = Array.from({ length: 10 }, (_, i) => `ast_${i}`);
const idAt: IdAt = (p) => ids[p];
const N = ids.length;
const none = { ctrl: false, shift: false };
const sorted = (s: ReadonlySet<string>) => [...s].sort();

describe("clickSelect (positions in, asset IDs out)", () => {
  it("plain click selects one", () => {
    const s = clickSelect(EMPTY_SELECTION, N, idAt, 2, none);
    expect(sorted(s.selected)).toEqual(["ast_2"]);
    expect([s.anchor, s.focus, s.primary]).toEqual([2, 2, "ast_2"]);
  });

  it("ctrl+click toggles and moves the primary", () => {
    let s = clickSelect(EMPTY_SELECTION, N, idAt, 2, none);
    s = clickSelect(s, N, idAt, 5, { ctrl: true, shift: false });
    expect(sorted(s.selected)).toEqual(["ast_2", "ast_5"]);
    expect(s.primary).toBe("ast_5");
    s = clickSelect(s, N, idAt, 5, { ctrl: true, shift: false });
    expect(sorted(s.selected)).toEqual(["ast_2"]);
    expect(s.primary).toBe("ast_2");
  });

  it("shift+click selects the range from the anchor in both directions", () => {
    let s = clickSelect(EMPTY_SELECTION, N, idAt, 3, none);
    s = clickSelect(s, N, idAt, 6, { ctrl: false, shift: true });
    expect(sorted(s.selected)).toEqual(["ast_3", "ast_4", "ast_5", "ast_6"]);
    s = clickSelect(s, N, idAt, 1, { ctrl: false, shift: true });
    expect(sorted(s.selected)).toEqual(["ast_1", "ast_2", "ast_3"]);
    expect(s.anchor).toBe(3);
  });

  it("ctrl+shift adds the range", () => {
    let s = clickSelect(EMPTY_SELECTION, N, idAt, 0, none);
    s = clickSelect(s, N, idAt, 7, { ctrl: true, shift: false });
    s = clickSelect(s, N, idAt, 9, { ctrl: true, shift: true });
    expect(sorted(s.selected)).toEqual(["ast_0", "ast_7", "ast_8", "ast_9"]);
  });

  it("an unloaded card (no id) changes nothing", () => {
    expect(clickSelect(EMPTY_SELECTION, N, () => undefined, 4, none)).toBe(EMPTY_SELECTION);
  });
});

describe("context, select all, clear, toggle, drag", () => {
  it("context click keeps a selection that contains the card, else replaces it", () => {
    const s = clickSelect(clickSelect(EMPTY_SELECTION, N, idAt, 1, none), N, idAt, 2, { ctrl: true, shift: false });
    expect(sorted(contextSelect(s, idAt, 2).selected)).toEqual(["ast_1", "ast_2"]);
    expect(sorted(contextSelect(s, idAt, 8).selected)).toEqual(["ast_8"]);
  });

  it("select all is capped", () => {
    expect(selectAll(EMPTY_SELECTION, N, idAt).selected.size).toBe(10);
    expect(selectAll(EMPTY_SELECTION, N, idAt, 4).selected.size).toBe(4);
  });

  it("clear keeps the cursor, drops the primary", () => {
    const s = clearSelection(clickSelect(EMPTY_SELECTION, N, idAt, 4, none));
    expect([s.selected.size, s.focus, s.primary]).toEqual([0, 4, null]);
  });

  it("ctrl+space toggles the focused card", () => {
    let s = moveSelection(EMPTY_SELECTION, N, idAt, "home", 4, 2, { shift: false, ctrl: true });
    expect([s.selected.size, s.focus]).toEqual([0, 0]);
    s = toggleFocused(s, idAt);
    expect(sorted(s.selected)).toEqual(["ast_0"]);
    s = toggleFocused(s, idAt);
    expect(s.selected.size).toBe(0);
  });

  it("drag takes the whole selection when the card is in it", () => {
    const s = clickSelect(clickSelect(EMPTY_SELECTION, N, idAt, 1, none), N, idAt, 3, { ctrl: true, shift: false });
    expect(dragIds(s, "ast_3").sort()).toEqual(["ast_1", "ast_3"]);
    expect(dragIds(s, "ast_9")).toEqual(["ast_9"]);
  });
});

describe("keyboard movement", () => {
  it("moveTarget on a 4-column grid of 10", () => {
    expect(moveTarget(-1, "right", 10, 4, 2)).toBe(0);
    expect(moveTarget(-1, "end", 10, 4, 2)).toBe(9);
    expect(moveTarget(5, "up", 10, 4, 2)).toBe(1);
    expect(moveTarget(1, "up", 10, 4, 2)).toBe(1); // top row stays
    expect(moveTarget(5, "down", 10, 4, 2)).toBe(9);
    expect(moveTarget(9, "down", 10, 4, 2)).toBe(9);
    expect(moveTarget(2, "pagedown", 10, 4, 1)).toBe(6);
    expect(moveTarget(2, "pageup", 10, 4, 5)).toBe(2);
    expect(moveTarget(0, "left", 10, 4, 2)).toBe(0);
  });

  it("arrow selects the target; shift extends from the anchor", () => {
    let s = moveSelection(EMPTY_SELECTION, N, idAt, "right", 4, 2, { shift: false, ctrl: false });
    expect(sorted(s.selected)).toEqual(["ast_0"]);
    s = moveSelection(s, N, idAt, "down", 4, 2, { shift: true, ctrl: false });
    expect(sorted(s.selected)).toEqual(["ast_0", "ast_1", "ast_2", "ast_3", "ast_4"]);
    expect(s.anchor).toBe(0);
    expect(s.focus).toBe(4);
  });
});
