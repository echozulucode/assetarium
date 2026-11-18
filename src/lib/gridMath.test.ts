import { describe, expect, it } from "vitest";
import { clampCell, computeGrid, MAX_CELL, MIN_CELL, pageRows, rowCount, rowOfIndex, rowsToIndexRange } from "./gridMath";

describe("computeGrid", () => {
  it("fills the width with whole columns", () => {
    const g = computeGrid(1000, 160);
    expect(g.columns).toBe(Math.floor((968 + 10) / 170));
    expect(g.columns * g.cardWidth + (g.columns - 1) * g.gap).toBeLessThanOrEqual(968);
    expect(g.rowHeight).toBe(g.cardHeight + g.gap);
  });

  it("always has one column, even in a tiny container", () => {
    expect(computeGrid(10, 160).columns).toBe(1);
  });

  it("clamps the cell size", () => {
    expect(clampCell(10)).toBe(MIN_CELL);
    expect(clampCell(1000)).toBe(MAX_CELL);
    expect(computeGrid(1000, 5).columns).toBe(computeGrid(1000, MIN_CELL).columns);
  });
});

describe("row math", () => {
  it("counts rows and maps indexes", () => {
    expect(rowCount(0, 4)).toBe(0);
    expect(rowCount(9, 4)).toBe(3);
    expect(rowOfIndex(7, 4)).toBe(1);
  });
  it("range of items covered by rows", () => {
    expect(rowsToIndexRange(1, 2, 4, 10)).toEqual([4, 10]);
    expect(rowsToIndexRange(0, -1, 4, 10)).toEqual([0, 0]);
    expect(rowsToIndexRange(5, 9, 4, 10)).toEqual([10, 10]);
  });
  it("page size leaves one row of context", () => {
    expect(pageRows(800, 200)).toBe(3);
    expect(pageRows(100, 200)).toBe(1);
  });
});
