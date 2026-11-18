import { describe, expect, it } from "vitest";
import { cellAt, cellRect, clampZoom, describeCell, fitZoom, gridDims, rowCells } from "./sheetMath";

const g = { tileW: 16, tileH: 16, margin: 0, spacing: 0 };

describe("sheet math", () => {
  it("derives columns and rows from the tile size", () => {
    expect(gridDims(128, 96, g)).toEqual({ cols: 8, rows: 6 });
    expect(gridDims(130, 100, g)).toEqual({ cols: 8, rows: 6 });
    expect(gridDims(128, 96, { tileW: 0, tileH: 16, margin: 0, spacing: 0 })).toEqual({ cols: 0, rows: 0 });
  });
  it("accounts for margin and spacing", () => {
    const s = { tileW: 16, tileH: 16, margin: 1, spacing: 2 };
    // 2 + 3*16 + 2*2 = 54
    expect(gridDims(54, 54, s)).toEqual({ cols: 3, rows: 3 });
    expect(cellRect(s, 2, 1)).toMatchObject({ x: 1 + 2 * 18, y: 1 + 18, w: 16, h: 16 });
  });
  it("finds the cell under a point and none in a gutter", () => {
    expect(cellAt(128, 96, g, 17, 33)).toMatchObject({ col: 1, row: 2, x: 16, y: 32 });
    expect(cellAt(128, 96, g, 128, 0)).toBeNull();
    const s = { tileW: 16, tileH: 16, margin: 0, spacing: 2 };
    expect(cellAt(54, 54, s, 17, 5)).toBeNull();
    expect(cellAt(54, 54, s, 18, 5)).toMatchObject({ col: 1 });
  });
  it("lists a row's cells and describes one as col,row", () => {
    expect(rowCells(128, 96, g, 3)).toHaveLength(8);
    expect(describeCell(cellRect(g, 3, 2))).toBe("3,2  x48 y32 16x16");
  });
  it("fits whole pixels when zooming in and clamps", () => {
    expect(fitZoom(128, 96, 316, 237)).toBe(2);
    expect(fitZoom(4000, 3000, 316, 237)).toBeLessThan(1);
    expect(clampZoom(1000)).toBe(64);
  });
});
