// Pure arithmetic of the raster viewer (WP-72U, contract v5 §19.25.3/§19.25.5): which rendered size
// to request, the base size zoom is measured against, fit, 1:1 and zoom around a point.

export interface Xf {
  /** Displayed CSS px per base px. */
  zoom: number;
  /** Top-left of the picture in the viewport, CSS px. */
  x: number;
  y: number;
}

export const RASTER_MIN_ZOOM = 0.02;
export const RASTER_MAX_ZOOM = 64;
/** The size a DXF render (no intrinsic size) is measured against: its 1024 render, one render px per CSS px. */
export const BASE_RENDER = 1024;

export const clampRasterZoom = (z: number) => Math.min(RASTER_MAX_ZOOM, Math.max(RASTER_MIN_ZOOM, z));

/** The rendered size to ask for: 2048 on a display with DPR ≥ 2, else 1024; from what the backend
 *  offers (`view.sizes`), the smallest size at or above that, else the largest. */
export function pickViewSize(sizes: number[], dpr: number): number {
  const offered = [...new Set(sizes.filter((s) => Number.isFinite(s) && s > 0))].sort((a, b) => a - b);
  if (offered.length === 0) return dpr >= 2 ? 2048 : 1024;
  const want = dpr >= 2 ? 2048 : 1024;
  return offered.find((s) => s >= want) ?? offered[offered.length - 1];
}

/** Size zoom is measured against: the intrinsic size when the backend knows it (SVG size, SWF
 *  stage, map px); otherwise the render normalized to its 1024 version, so 1:1 is the same on
 *  every display. Null until something is known. */
export function baseSize(view: { width?: number; height?: number }, natural: { w: number; h: number } | null, requested: number): { w: number; h: number } | null {
  if (view.width && view.height && view.width > 0 && view.height > 0) return { w: view.width, h: view.height };
  if (!natural || natural.w <= 0 || natural.h <= 0 || requested <= 0) return null;
  const k = BASE_RENDER / requested;
  return { w: natural.w * k, h: natural.h * k };
}

/** Fit the whole picture in the viewport with `pad` CSS px on each side, centred. Unlike pixel art,
 *  a vector render is not snapped to whole zoom steps. */
export function fitXf(base: { w: number; h: number }, vw: number, vh: number, pad = 12, top = 0): Xf {
  const ah = vh - top;
  if (base.w <= 0 || base.h <= 0 || vw <= 0 || ah <= 0) return { zoom: 1, x: 0, y: top };
  const zoom = clampRasterZoom(Math.min((vw - pad * 2) / base.w, (ah - pad * 2) / base.h));
  return { zoom, x: (vw - base.w * zoom) / 2, y: top + (ah - base.h * zoom) / 2 };
}

/** Zoom by `factor` (or to 1:1) keeping the viewport point `at` fixed. */
export function zoomAround(p: Xf, factor: number | "one", at: { x: number; y: number }): Xf {
  const zoom = clampRasterZoom(factor === "one" ? 1 : p.zoom * factor);
  return { zoom, x: at.x - ((at.x - p.x) / p.zoom) * zoom, y: at.y - ((at.y - p.y) / p.zoom) * zoom };
}

/** "64 × 64 px" when the intrinsic size is known. */
export function sizeLabel(view: { width?: number; height?: number }): string | null {
  return view.width && view.height ? `${view.width} × ${view.height} px` : null;
}

export function zoomLabel(z: number): string {
  return `${z >= 10 ? Math.round(z * 100) : +(z * 100).toFixed(z < 0.1 ? 1 : 0)}%`;
}
