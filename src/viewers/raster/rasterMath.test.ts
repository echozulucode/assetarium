// WP-72U: the raster viewer's arithmetic (contract v5 §19.25.3/§19.25.5).
import { describe, expect, it } from "vitest";
import { baseSize, fitXf, pickViewSize, RASTER_MAX_ZOOM, RASTER_MIN_ZOOM, sizeLabel, zoomAround } from "./rasterMath";

describe("view size", () => {
  it("asks for 1024 below DPR 2 and 2048 at DPR 2 and above", () => {
    expect(pickViewSize([1024, 2048], 1)).toBe(1024);
    expect(pickViewSize([1024, 2048], 1.25)).toBe(1024);
    expect(pickViewSize([1024, 2048], 1.99)).toBe(1024);
    expect(pickViewSize([1024, 2048], 2)).toBe(2048);
    expect(pickViewSize([2048, 1024], 3)).toBe(2048);
  });

  it("uses only what the backend offers", () => {
    expect(pickViewSize([1024], 2)).toBe(1024);
    expect(pickViewSize([2048], 1)).toBe(2048);
    expect(pickViewSize([512, 4096], 1)).toBe(4096);
    expect(pickViewSize([], 2)).toBe(2048);
    expect(pickViewSize([NaN, -1], 1)).toBe(1024);
  });
});

describe("base size (what 1:1 means)", () => {
  it("is the intrinsic size when known (SVG size, SWF stage, map px)", () => {
    expect(baseSize({ width: 64, height: 48 }, { w: 1024, h: 768 }, 1024)).toEqual({ w: 64, h: 48 });
    expect(baseSize({ width: 550, height: 400 }, null, 2048)).toEqual({ w: 550, h: 400 });
  });

  it("is the 1024 render for a DXF (no intrinsic size), whichever render was loaded", () => {
    expect(baseSize({}, { w: 1024, h: 768 }, 1024)).toEqual({ w: 1024, h: 768 });
    expect(baseSize({}, { w: 2048, h: 1536 }, 2048)).toEqual({ w: 1024, h: 768 });
    expect(baseSize({}, null, 1024)).toBeNull();
    expect(baseSize({ width: 0, height: 0 }, null, 1024)).toBeNull();
  });
});

describe("fit, 1:1 and zoom", () => {
  it("fit centres the whole picture with padding, below the top strip, without integer snapping", () => {
    const xf = fitXf({ w: 550, h: 400 }, 316, 237, 12, 64);
    expect(xf.zoom).toBeCloseTo(Math.min((316 - 24) / 550, (237 - 64 - 24) / 400), 10);
    expect(xf.x).toBeCloseTo((316 - 550 * xf.zoom) / 2, 10);
    expect(xf.y).toBeCloseTo(64 + (237 - 64 - 400 * xf.zoom) / 2, 10);
    // a small icon is enlarged by a fractional factor (vector renders are not pixel art)
    const icon = fitXf({ w: 48, h: 48 }, 316, 237, 12, 0);
    expect(icon.zoom).toBeCloseTo((237 - 24) / 48, 10);
    expect(Number.isInteger(icon.zoom)).toBe(false);
  });

  it("1:1 shows one base px per CSS px and keeps the point under the cursor", () => {
    const p = { zoom: 0.25, x: 10, y: 20 };
    const at = { x: 100, y: 80 };
    const one = zoomAround(p, "one", at);
    expect(one.zoom).toBe(1);
    // the image point under `at` stays under `at`
    const before = { x: (at.x - p.x) / p.zoom, y: (at.y - p.y) / p.zoom };
    expect(one.x + before.x * one.zoom).toBeCloseTo(at.x, 10);
    expect(one.y + before.y * one.zoom).toBeCloseTo(at.y, 10);
  });

  it("zoom steps multiply and clamp", () => {
    let xf = { zoom: 1, x: 0, y: 0 };
    xf = zoomAround(xf, 1.25, { x: 0, y: 0 });
    expect(xf.zoom).toBeCloseTo(1.25, 10);
    for (let i = 0; i < 100; i++) xf = zoomAround(xf, 1.25, { x: 50, y: 50 });
    expect(xf.zoom).toBe(RASTER_MAX_ZOOM);
    for (let i = 0; i < 200; i++) xf = zoomAround(xf, 0.8, { x: 50, y: 50 });
    expect(xf.zoom).toBe(RASTER_MIN_ZOOM);
  });

  it("labels the intrinsic size only when known", () => {
    expect(sizeLabel({ width: 64, height: 64 })).toBe("64 × 64 px");
    expect(sizeLabel({})).toBeNull();
  });
});
