// Pure grid arithmetic for the sheet slicer. Image-space pixels throughout.
export interface GridSpec {
  tileW: number;
  tileH: number;
  margin: number;
  spacing: number;
}

export interface Cell {
  col: number;
  row: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

export function gridDims(imgW: number, imgH: number, g: GridSpec): { cols: number; rows: number } {
  if (g.tileW < 1 || g.tileH < 1) return { cols: 0, rows: 0 };
  const cols = Math.floor((imgW - 2 * g.margin + g.spacing) / (g.tileW + g.spacing));
  const rows = Math.floor((imgH - 2 * g.margin + g.spacing) / (g.tileH + g.spacing));
  return { cols: Math.max(0, cols), rows: Math.max(0, rows) };
}

export function cellRect(g: GridSpec, col: number, row: number): Cell {
  return { col, row, x: g.margin + col * (g.tileW + g.spacing), y: g.margin + row * (g.tileH + g.spacing), w: g.tileW, h: g.tileH };
}

/** The cell under an image-space point, or null on a margin, a gutter or outside the grid. */
export function cellAt(imgW: number, imgH: number, g: GridSpec, px: number, py: number): Cell | null {
  const { cols, rows } = gridDims(imgW, imgH, g);
  const ax = px - g.margin;
  const ay = py - g.margin;
  if (ax < 0 || ay < 0) return null;
  const col = Math.floor(ax / (g.tileW + g.spacing));
  const row = Math.floor(ay / (g.tileH + g.spacing));
  if (col >= cols || row >= rows) return null;
  if (ax - col * (g.tileW + g.spacing) >= g.tileW || ay - row * (g.tileH + g.spacing) >= g.tileH) return null;
  return cellRect(g, col, row);
}

export function rowCells(imgW: number, imgH: number, g: GridSpec, row: number): Cell[] {
  const { cols } = gridDims(imgW, imgH, g);
  return Array.from({ length: cols }, (_, c) => cellRect(g, c, row));
}

export function describeCell(c: Cell): string {
  return `${c.col},${c.row}  x${c.x} y${c.y} ${c.w}x${c.h}`;
}

/** Zoom limits and the fit zoom for a viewport. */
export const MIN_ZOOM = 0.05;
export const MAX_ZOOM = 64;
export const PIXEL_GRID_ZOOM = 8;

export function fitZoom(imgW: number, imgH: number, vw: number, vh: number, pad = 12): number {
  if (!imgW || !imgH || vw <= 0 || vh <= 0) return 1;
  const z = Math.min((vw - pad * 2) / imgW, (vh - pad * 2) / imgH);
  // whole-pixel zooms stay crisp for pixel art once there is room for 2x or more
  const snapped = z >= 2 ? Math.floor(z) : z;
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, snapped));
}

export function clampZoom(z: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));
}
