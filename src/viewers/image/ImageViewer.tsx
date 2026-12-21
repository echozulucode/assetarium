import { Copy, FlipHorizontal2, FlipVertical2, Grid3x3, Maximize, Minus, Plus, RotateCw, Square, Pause, Play } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as RPointerEvent } from "react";
import { createPortal } from "react-dom";
import type { AssetView } from "../../api/types";
import { useElementSize } from "../../hooks/useElementSize";
import { useApp } from "../../stores/appStore";
import { toast } from "../../stores/uiStore";
import { Notice, ToolButton } from "../ui";
import { viewerUrl } from "../urls";
import { type Cell, type GridSpec, cellAt, cellRect, clampZoom, describeCell, fitZoom, gridDims, PIXEL_GRID_ZOOM, rowCells } from "./sheetMath";

type Bg = "checker" | "white" | "dark";
const NEXT_BG: Record<Bg, Bg> = { checker: "white", white: "dark", dark: "checker" };

interface Pt {
  x: number;
  y: number;
}

function drawBackground(ctx: CanvasRenderingContext2D, w: number, h: number, bg: Bg) {
  if (bg === "white") ctx.fillStyle = "#ffffff";
  else if (bg === "dark") ctx.fillStyle = "#0f1114";
  else {
    ctx.fillStyle = "#22252a";
    ctx.fillRect(0, 0, w, h);
    ctx.fillStyle = "#2a2d33";
    const s = 12;
    for (let y = 0; y < h; y += s) for (let x = ((y / s) % 2) * s; x < w; x += s * 2) ctx.fillRect(x, y, s, s);
    return;
  }
  ctx.fillRect(0, 0, w, h);
}

/** `#rrggbb` (or `#rrggbbaa` when not opaque) from `r,g,b,a`. */
export function hexOf(rgba: string): string {
  const [r, g, b, a] = rgba.split(",").map(Number);
  const h = (n: number) => n.toString(16).padStart(2, "0");
  return `#${h(r)}${h(g)}${h(b)}${a === 255 ? "" : h(a)}`;
}

/** `full`: the full-screen preview (contract v5 §19.27.5) adds colour copy and view-only flip and rotate. */
export function ImageViewer({ view, extras, full = false }: { view: AssetView; extras: HTMLElement | null; full?: boolean }) {
  const v = view.viewer;
  const sheet = v.kind === "sheet";
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const size = useElementSize(hostRef);
  const settingsBg = useApp((s) => s.settings?.background ?? "checker");
  const [bg, setBg] = useState<Bg>(settingsBg);
  const [img, setImg] = useState<HTMLImageElement | null>(null);
  const [problem, setProblem] = useState<string | null>(v.problem);
  // zoom and pan move together (zooming keeps the point under the cursor fixed), so one state object
  const [xf, setXf] = useState({ zoom: 1, x: 0, y: 0 });
  const { zoom } = xf;
  const pan = useMemo<Pt>(() => ({ x: xf.x, y: xf.y }), [xf.x, xf.y]);
  const [pixelGrid, setPixelGrid] = useState(true);
  const [overlay, setOverlay] = useState(true);
  const detected = v.grid;
  const [spec, setSpec] = useState<GridSpec>({ tileW: detected?.tileW ?? 16, tileH: detected?.tileH ?? 16, margin: detected?.margin ?? 0, spacing: detected?.spacing ?? 0 });
  const [hover, setHover] = useState<{ px: number; py: number; cell: Cell | null; rgba: string | null } | null>(null);
  const [selected, setSelected] = useState<Cell | null>(null);
  const [frame, setFrame] = useState<string | null>(null);
  // View-only orientation in the full-screen preview; the file never changes.
  const [flip, setFlip] = useState({ h: false, v: false, rot: 0 });
  const oriented = flip.h || flip.v || flip.rot !== 0;
  const fitted = useRef(false);
  const drag = useRef<{ x: number; y: number; px: number; py: number; moved: boolean } | null>(null);
  const probe = useRef<CanvasRenderingContext2D | null>(null);

  const url = v.main ? viewerUrl(v.main, sheet ? "sheet" : "image") : null;
  useEffect(() => {
    if (!url) return;
    let cancelled = false;
    const im = new Image();
    im.crossOrigin = "anonymous";
    im.onload = () => {
      if (cancelled) return;
      setImg(im);
      fitted.current = false;
      // a readable copy for pixel colours; tainted canvases just disable the readout
      try {
        const c = document.createElement("canvas");
        c.width = im.naturalWidth;
        c.height = im.naturalHeight;
        const cx = c.getContext("2d", { willReadFrequently: true });
        cx?.drawImage(im, 0, 0);
        cx?.getImageData(0, 0, 1, 1);
        probe.current = cx;
      } catch {
        probe.current = null;
      }
    };
    im.onerror = () => !cancelled && setProblem("The image could not be loaded.");
    im.src = url;
    return () => {
      cancelled = true;
      im.onload = null;
      im.onerror = null;
      probe.current = null;
    };
  }, [url]);

  const iw = img?.naturalWidth ?? v.width ?? 0;
  const ih = img?.naturalHeight ?? v.height ?? 0;
  const dims = useMemo(() => gridDims(iw, ih, spec), [iw, ih, spec]);

  const fit = useCallback(() => {
    if (!iw || !size.width) return;
    // leave a strip at the top for the badge and the toolbar
    const top = 64;
    const availH = size.height - top - 8;
    const z = fitZoom(iw, ih, size.width, availH, 8);
    setXf({ zoom: z, x: Math.round((size.width - iw * z) / 2), y: Math.round(top + (availH - ih * z) / 2) });
  }, [iw, ih, size.width, size.height]);

  useLayoutEffect(() => {
    if (img && size.width && !fitted.current) {
      fitted.current = true;
      fit();
    }
  }, [img, size.width, size.height, fit]);

  const zoomAt = useCallback(
    (factor: number | "one", at?: Pt) => {
      const cx = at?.x ?? size.width / 2;
      const cy = at?.y ?? size.height / 2;
      setXf((p) => {
        const nz = clampZoom(factor === "one" ? 1 : p.zoom * factor);
        return { zoom: nz, x: cx - ((cx - p.x) / p.zoom) * nz, y: cy - ((cy - p.y) / p.zoom) * nz };
      });
    },
    [size.width, size.height],
  );

  // ---- drawing ----
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !size.width) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.round(size.width * dpr);
    canvas.height = Math.round(size.height * dpr);
    const ctx = canvas.getContext("2d")!;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    drawBackground(ctx, size.width, size.height, bg);
    if (!img) return;
    ctx.imageSmoothingEnabled = zoom < 1;
    ctx.drawImage(img, pan.x, pan.y, iw * zoom, ih * zoom);
    const sx = (x: number) => Math.round(pan.x + x * zoom) + 0.5;
    const sy = (y: number) => Math.round(pan.y + y * zoom) + 0.5;
    if (pixelGrid && zoom >= PIXEL_GRID_ZOOM) {
      ctx.strokeStyle = "rgba(128,128,128,0.35)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let x = 0; x <= iw; x++) {
        const X = sx(x);
        if (X < 0 || X > size.width) continue;
        ctx.moveTo(X, Math.max(0, sy(0)));
        ctx.lineTo(X, Math.min(size.height, sy(ih)));
      }
      for (let y = 0; y <= ih; y++) {
        const Y = sy(y);
        if (Y < 0 || Y > size.height) continue;
        ctx.moveTo(Math.max(0, sx(0)), Y);
        ctx.lineTo(Math.min(size.width, sx(iw)), Y);
      }
      ctx.stroke();
    }
    if (sheet && overlay) {
      ctx.lineWidth = 1;
      const rect = (x: number, y: number, w: number, h: number, stroke: string, fill?: string) => {
        if (fill) {
          ctx.fillStyle = fill;
          ctx.fillRect(pan.x + x * zoom, pan.y + y * zoom, w * zoom, h * zoom);
        }
        ctx.strokeStyle = stroke;
        ctx.strokeRect(sx(x), sy(y), Math.round(w * zoom), Math.round(h * zoom));
      };
      if (detected && detected.frames.length) {
        for (const [name, x, y, w, h] of detected.frames) rect(x, y, w, h, name === frame ? "#7aa2ff" : "rgba(122,162,255,0.55)", name === frame ? "rgba(122,162,255,0.25)" : undefined);
      } else {
        ctx.strokeStyle = "rgba(122,162,255,0.6)";
        ctx.beginPath();
        for (let c = 0; c < dims.cols; c++) for (let r = 0; r < dims.rows; r++) {
          const cell = cellRect(spec, c, r);
          ctx.rect(sx(cell.x), sy(cell.y), Math.round(cell.w * zoom), Math.round(cell.h * zoom));
        }
        ctx.stroke();
      }
      if (hover?.cell) rect(hover.cell.x, hover.cell.y, hover.cell.w, hover.cell.h, "#ffffff", "rgba(255,255,255,0.12)");
      if (selected) rect(selected.x, selected.y, selected.w, selected.h, "#f0b24a", "rgba(240,178,74,0.22)");
    }
  }, [img, size.width, size.height, zoom, pan, bg, pixelGrid, overlay, sheet, spec, dims, hover, selected, detected, frame, iw, ih]);

  // ---- interaction ----
  const toImage = (e: { clientX: number; clientY: number }): { local: Pt; px: number; py: number } => {
    const r = canvasRef.current!.getBoundingClientRect();
    const local = { x: e.clientX - r.left, y: e.clientY - r.top };
    return { local, px: Math.floor((local.x - pan.x) / zoom), py: Math.floor((local.y - pan.y) / zoom) };
  };
  const onWheel = (e: React.WheelEvent) => {
    const { local } = toImage(e);
    zoomAt(e.deltaY < 0 ? 1.25 : 0.8, local);
  };
  const onDown = (e: RPointerEvent) => {
    (e.target as Element).setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, px: pan.x, py: pan.y, moved: false };
  };
  const onMove = (e: RPointerEvent) => {
    const d = drag.current;
    if (d) {
      if (Math.abs(e.clientX - d.x) + Math.abs(e.clientY - d.y) > 3) d.moved = true;
      if (d.moved) {
        setXf((p) => ({ ...p, x: d.px + e.clientX - d.x, y: d.py + e.clientY - d.y }));
        return;
      }
    }
    // A flipped or rotated view has no pixel readout (its pointer mapping is the plain one).
    if (oriented) return setHover(null);
    const { px, py } = toImage(e);
    if (px < 0 || py < 0 || px >= iw || py >= ih) return setHover(null);
    let rgba: string | null = null;
    try {
      const p = probe.current?.getImageData(px, py, 1, 1).data;
      if (p) rgba = `${p[0]},${p[1]},${p[2]},${p[3]}`;
    } catch {
      /* tainted */
    }
    setHover({ px, py, cell: sheet ? cellAt(iw, ih, spec, px, py) : null, rgba });
  };
  const onUp = (e: RPointerEvent) => {
    const d = drag.current;
    drag.current = null;
    if (d && !d.moved && sheet) {
      const { px, py } = toImage(e);
      const c = cellAt(iw, ih, spec, px, py);
      setSelected(c);
      setFrame(null);
    } else if (d && !d.moved && full && hover?.rgba) {
      // Full-screen preview: a click copies the colour under the pointer.
      void copyText(hexOf(hover.rgba));
    }
  };

  // ---- row animation ----
  const [playing, setPlaying] = useState(true);
  const [fps, setFps] = useState(8);
  const rowRef = useRef<HTMLCanvasElement>(null);
  const [stepIdx, setStepIdx] = useState(0);
  const rowFrames = useMemo(() => {
    if (!sheet || !selected || selected.row < 0 || !img) return [] as Cell[];
    const all = rowCells(iw, ih, spec, selected.row);
    // skip fully transparent cells when the pixels are readable
    const cx = probe.current;
    if (!cx) return all;
    try {
      const keep = all.filter((c) => cx.getImageData(c.x, c.y, c.w, c.h).data.some((v, i) => i % 4 === 3 && v > 0));
      return keep.length ? keep : all;
    } catch {
      return all;
    }
  }, [sheet, selected, img, iw, ih, spec]);

  useEffect(() => {
    if (!playing || rowFrames.length < 2) return;
    const t = setInterval(() => setStepIdx((i) => i + 1), 1000 / fps);
    return () => clearInterval(t);
  }, [playing, fps, rowFrames.length]);

  useEffect(() => {
    const c = rowRef.current;
    if (!c || !img || !rowFrames.length) return;
    const f = rowFrames[stepIdx % rowFrames.length];
    c.width = f.w;
    c.height = f.h;
    const cx = c.getContext("2d")!;
    cx.imageSmoothingEnabled = false;
    cx.clearRect(0, 0, f.w, f.h);
    cx.drawImage(img, f.x, f.y, f.w, f.h, 0, 0, f.w, f.h);
  }, [img, rowFrames, stepIdx]);

  const copyText = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast.info("Copied", text);
    } catch {
      toast.error("Could not copy to the clipboard");
    }
  };

  const status = hover ? `${hover.px},${hover.py}${hover.rgba ? `  rgba(${hover.rgba})${full ? `  ${hexOf(hover.rgba)}` : ""}` : ""}${hover.cell ? `  ·  cell ${hover.cell.col},${hover.cell.row}` : ""}` : `${iw} x ${ih}`;
  const num = (k: keyof GridSpec, label: string, min: number) => (
    <label className="flex min-w-0 flex-col gap-0.5 text-[11px] text-fg-subtle">
      {label}
      <input type="number" min={min} max={4096} value={spec[k]} aria-label={label} onChange={(e) => setSpec({ ...spec, [k]: Math.max(min, Math.floor(Number(e.target.value) || min)) })} className="focus-ring h-6 w-full rounded-[5px] border border-line bg-surface-2 px-1.5 text-[12px] text-fg" />
    </label>
  );

  return (
    <div ref={hostRef} className="absolute inset-0" data-viewer={sheet ? "sheet" : "image"} data-zoom={zoom.toFixed(3)} data-selected={selected ? `${selected.col},${selected.row}` : ""} data-cols={dims.cols} data-rows={dims.rows}>
      <canvas
        ref={canvasRef}
        onWheel={onWheel}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerLeave={() => setHover(null)}
        className="block h-full w-full cursor-crosshair touch-none"
        data-oriented={oriented ? `${flip.h ? "h" : ""}${flip.v ? "v" : ""}${flip.rot * 90}` : ""}
        style={{ width: size.width, height: size.height, transform: oriented ? `scale(${flip.h ? -1 : 1}, ${flip.v ? -1 : 1}) rotate(${flip.rot * 90}deg)` : undefined }}
        aria-label="Image preview. Scroll to zoom, drag to pan."
      />
      <div className="absolute top-9 right-2 flex items-center gap-0.5 rounded-[7px] bg-bg/75 p-0.5 backdrop-blur-sm">
        <ToolButton label="Zoom out" onClick={() => zoomAt(0.8)}><Minus size={13} /></ToolButton>
        <span className="w-10 text-center text-[11px] text-fg-muted tabular-nums">{zoom >= 1 ? `${Math.round(zoom * 100)}%` : `${(zoom * 100).toFixed(0)}%`}</span>
        <ToolButton label="Zoom in" onClick={() => zoomAt(1.25)}><Plus size={13} /></ToolButton>
        <ToolButton label="Fit to view" onClick={fit}><Maximize size={13} /></ToolButton>
        <ToolButton label="Actual size (1:1)" onClick={() => zoomAt("one")}>1:1</ToolButton>
        <ToolButton label="Pixel grid (zoom 800% and up)" active={pixelGrid} onClick={() => setPixelGrid(!pixelGrid)}><Grid3x3 size={13} /></ToolButton>
        <ToolButton label="Background" onClick={() => setBg(NEXT_BG[bg])}><Square size={13} fill={bg === "white" ? "currentColor" : "none"} /></ToolButton>
        {sheet && <ToolButton label="Cell grid" active={overlay} onClick={() => setOverlay(!overlay)}>Cells</ToolButton>}
        {full && (
          <>
            <ToolButton label="Flip horizontally (view only)" active={flip.h} onClick={() => setFlip({ ...flip, h: !flip.h })}><FlipHorizontal2 size={13} /></ToolButton>
            <ToolButton label="Flip vertically (view only)" active={flip.v} onClick={() => setFlip({ ...flip, v: !flip.v })}><FlipVertical2 size={13} /></ToolButton>
            <ToolButton label="Rotate 90° (view only)" active={flip.rot !== 0} onClick={() => setFlip({ ...flip, rot: (flip.rot + 1) % 4 })}><RotateCw size={13} /></ToolButton>
          </>
        )}
      </div>
      <div className="absolute right-2 bottom-2 left-2 flex flex-col gap-1">
        {problem && <Notice>{problem}</Notice>}
        <div className="flex items-center gap-1">
          <div className="min-w-0 truncate rounded-[6px] bg-bg/75 px-2 py-1 text-[10.5px] text-fg-muted tabular-nums backdrop-blur-sm" data-testid="pixel-readout">{status}</div>
          {!sheet && hover && <ToolButton label="Copy pixel position" onClick={() => void copyText(`${hover.px},${hover.py}`)}><Copy size={12} /></ToolButton>}
        </div>
      </div>
      {sheet && extras && createPortal(
        <div className="mt-2 rounded-[10px] border border-line bg-surface-2 p-2.5" data-testid="slicer-panel">
          <div className="grid grid-cols-4 gap-x-2 gap-y-1.5">
            {num("tileW", "Tile W", 1)}
            {num("tileH", "Tile H", 1)}
            {num("margin", "Margin", 0)}
            {num("spacing", "Spacing", 0)}
          </div>
          <div className="mt-2 flex items-center justify-between gap-2 text-[11.5px] text-fg-muted">
            <span data-testid="grid-summary">{dims.cols} x {dims.rows} cells{detected ? ` · detected ${detected.tileW}x${detected.tileH} (${detected.method}, ${Math.round(detected.confidence * 100)}%)` : ""}</span>
            {detected && <button type="button" className="focus-ring rounded-[5px] px-1.5 py-0.5 text-accent hover:bg-accent-soft" onClick={() => setSpec({ tileW: detected.tileW, tileH: detected.tileH, margin: detected.margin, spacing: detected.spacing })}>Reset</button>}
          </div>
          <div className="mt-2 flex items-center gap-2" data-testid="selected-cell">
            {selected ? (
              <>
                <canvas ref={rowRef} className="h-14 w-14 shrink-0 rounded-[6px] border border-line checkerboard" style={{ imageRendering: "pixelated" }} aria-label="Selected row animation" />
                <div className="min-w-0 flex-1 text-[12px]">
                  <div className="truncate font-medium text-fg tabular-nums">{selected.col >= 0 ? `${selected.col},${selected.row}` : frame}</div>
                  <div className="text-fg-subtle tabular-nums">x {selected.x}  y {selected.y}  {selected.w} x {selected.h}</div>
                  <div className="mt-1 flex items-center gap-1">
                    <ToolButton label={playing ? "Pause row animation" : "Play row animation"} onClick={() => setPlaying(!playing)}>{playing ? <Pause size={12} /> : <Play size={12} />}</ToolButton>
                    <label className="flex items-center gap-1 text-[11px] text-fg-subtle">fps<input type="number" min={1} max={30} value={fps} onChange={(e) => setFps(Math.min(30, Math.max(1, Number(e.target.value) || 8)))} aria-label="Frames per second" className="focus-ring h-6 w-11 rounded-[5px] border border-line bg-surface px-1 text-[12px] text-fg" /></label>
                    <ToolButton label="Copy cell" onClick={() => void copyText(selected.col >= 0 ? describeCell(selected) : `${frame}  x${selected.x} y${selected.y} ${selected.w}x${selected.h}`)}><Copy size={12} /> Copy</ToolButton>
                  </div>
                </div>
              </>
            ) : (
              <span className="text-[11.5px] text-fg-subtle">Click a cell to see its column, row and pixel rectangle, and to play its row.</span>
            )}
          </div>
          {detected && detected.frames.length > 0 && (
            <ul className="scroll-quiet mt-2 max-h-28 overflow-y-auto text-[11.5px]" aria-label="Atlas frames">
              {detected.frames.slice(0, 500).map(([name, x, y, w, h]) => (
                <li key={`${name}:${x},${y}`}>
                  <button type="button" onClick={() => { setFrame(name); setSelected({ col: -1, row: -1, x, y, w, h }); }} className={`focus-ring flex w-full items-center justify-between gap-2 rounded px-1.5 py-0.5 text-left hover:bg-surface ${frame === name ? "text-accent" : "text-fg-muted"}`}>
                    <span className="truncate">{name}</span>
                    <span className="shrink-0 text-fg-subtle tabular-nums">{w}x{h}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>,
        extras,
      )}
    </div>
  );
}
