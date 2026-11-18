// Pure layout math for the virtualized gallery grid (Iconarium's, with a continuous cell size).
export const MIN_CELL = 96;
export const MAX_CELL = 320;

export const GRID_PADDING = 16;
export const GRID_GAP = 10;
export const LABEL_HEIGHT = 40;

export interface GridLayout {
  columns: number;
  cardWidth: number;
  thumbHeight: number;
  cardHeight: number;
  /** Card height + gap. */
  rowHeight: number;
  gap: number;
  padding: number;
}

export function clampCell(n: number): number {
  return Math.max(MIN_CELL, Math.min(MAX_CELL, Math.round(n)));
}

export function computeGrid(containerWidth: number, cellSize: number): GridLayout {
  const min = clampCell(cellSize);
  const padding = GRID_PADDING;
  const gap = GRID_GAP;
  const inner = Math.max(0, containerWidth - padding * 2);
  const columns = Math.max(1, Math.floor((inner + gap) / (min + gap)));
  const cardWidth = Math.max(40, Math.floor((inner - gap * (columns - 1)) / columns));
  const thumbHeight = Math.round(cardWidth * 0.82);
  const cardHeight = thumbHeight + LABEL_HEIGHT;
  return { columns, cardWidth, thumbHeight, cardHeight, rowHeight: cardHeight + gap, gap, padding };
}

export function rowCount(total: number, columns: number): number {
  return total <= 0 ? 0 : Math.ceil(total / Math.max(1, columns));
}

export function rowOfIndex(index: number, columns: number): number {
  return Math.floor(index / Math.max(1, columns));
}

/** Item index range [start, end) covered by rows [firstRow, lastRow] inclusive. */
export function rowsToIndexRange(firstRow: number, lastRow: number, columns: number, total: number): [number, number] {
  if (total <= 0 || lastRow < firstRow) return [0, 0];
  const start = Math.max(0, firstRow * columns);
  const end = Math.min(total, (lastRow + 1) * columns);
  return [Math.min(start, end), end];
}

/** Number of full rows visible in a viewport (PageUp/PageDown). */
export function pageRows(viewportHeight: number, rowHeight: number): number {
  return Math.max(1, Math.floor(viewportHeight / Math.max(1, rowHeight)) - 1);
}
