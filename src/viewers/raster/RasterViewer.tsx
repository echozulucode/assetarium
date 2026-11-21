// The raster viewer (WP-72U, contract v5 §19.25.3–§19.25.5): SVG, SWF, TMX, DXF and MAT are shown
// only as PNG renders from the `thumb` protocol (`view.sizes`, 2048 on a DPR ≥ 2 display). Their
// source bytes are never requested: this viewer has no `pack` URL at all. Fit, 1:1 (against the
// intrinsic size when known), zoom with the wheel or the buttons, drag to pan. An SWF with a timeline
// (WP-76U, §19.26.5) shows its sampled frames instead, from `thumb` frame URLs, with the scrubber.
import { Maximize, Minus, Plus, Square } from "lucide-react";
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type PointerEvent as RPointerEvent } from "react";
import { createPortal } from "react-dom";
import type { AssetView } from "../../api/types";
import { backend } from "../../app/backendRef";
import { useElementSize } from "../../hooks/useElementSize";
import { useApp } from "../../stores/appStore";
import { MaterialTable } from "../material/MaterialTable";
import { readUnityMat, unityMatRep } from "../material/unitymat";
import { Notice, ToolButton } from "../ui";
import { baseSize, fitXf, pickViewSize, sizeLabel, zoomAround, zoomLabel, type Xf } from "./rasterMath";
import { playable } from "./scrubMath";
import { SwfScrubber, useSwfScrubber } from "./SwfScrubber";

type Bg = "checker" | "white" | "dark";
const NEXT_BG: Record<Bg, Bg> = { checker: "white", white: "dark", dark: "checker" };
const BG_CLASS: Record<Bg, string> = { checker: "checkerboard", white: "bg-white", dark: "bg-[var(--viewer-dark)]" };
/** Room left at the top for the kind badge and the toolbar, and at the bottom for the readout
 *  (and the SWF scrubber above it). */
const TOP = 64;
const BOTTOM = 28;
const SCRUBBER = 34;

/** The file format behind a raster view. The backend leaves `viewer.format` empty for `raster`
 *  (§19.25.5), so it comes from the asset's representation. */
export function rasterFormat(view: AssetView): string {
  return (view.viewer.format ?? view.detail.reps[0]?.format ?? view.formats[0] ?? "").toLowerCase();
}

/** The `thumb` URL of the render this display should show, and the size asked for. */
export function rasterSource(view: AssetView, dpr: number): { url: string; size: number } | null {
  const rv = view.viewer.view;
  if (!rv) return null;
  const size = pickViewSize(rv.sizes, dpr);
  return { url: backend().thumbnailUrl({ id: view.detail.id, thumbVersion: rv.version }, size), size };
}

export function RasterViewer({ view, extras }: { view: AssetView; extras: HTMLElement | null }) {
  const v = view.viewer;
  const rv = v.view;
  const hostRef = useRef<HTMLDivElement>(null);
  const size = useElementSize(hostRef);
  const settingsBg = useApp((s) => s.settings?.background ?? "checker");
  // Line drawings come with a transparent background and dark lines: start on white.
  const fmt = rasterFormat(view);
  const [bg, setBg] = useState<Bg>(fmt === "dxf" ? "white" : settingsBg);
  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  // With a timeline the frames replace the still render: it is not requested at all.
  const timed = playable(rv?.timeline);
  const src = useMemo(() => (timed ? null : rasterSource(view, dpr)), [view, dpr, timed]);
  const scrub = useSwfScrubber({ id: view.detail.id, version: rv?.version ?? "", timeline: rv?.timeline, dpr, viewportWidth: size.width });
  const imageUrl = timed ? (scrub?.url ?? null) : (src?.url ?? null);
  const requested = timed ? (scrub?.size ?? 0) : (src?.size ?? 0);
  const [natural, setNatural] = useState<{ w: number; h: number } | null>(null);
  const [failed, setFailed] = useState(false);
  const [xf, setXf] = useState<Xf | null>(null);
  const fitted = useRef(false);
  const drag = useRef<{ x: number; y: number; px: number; py: number } | null>(null);

  const base = useMemo(() => (rv && requested ? baseSize(rv, natural, requested) : null), [rv, natural, requested]);

  const fit = useCallback(() => {
    if (!base || !size.width) return;
    setXf(fitXf(base, size.width, size.height - BOTTOM - (timed ? SCRUBBER : 0), 12, TOP));
  }, [base, size.width, size.height, timed]);

  useLayoutEffect(() => {
    if (base && size.width && !fitted.current) {
      fitted.current = true;
      fit();
    }
  }, [base, size.width, fit]);

  const zoomBy = useCallback(
    (factor: number | "one", at?: { x: number; y: number }) => {
      setXf((p) => (p ? zoomAround(p, factor, at ?? { x: size.width / 2, y: size.height / 2 }) : p));
    },
    [size.width, size.height],
  );

  const local = (e: { clientX: number; clientY: number }) => {
    const r = hostRef.current!.getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };
  const onWheel = (e: React.WheelEvent) => zoomBy(e.deltaY < 0 ? 1.25 : 0.8, local(e));
  const onDown = (e: RPointerEvent) => {
    if (!xf) return;
    (e.currentTarget as Element).setPointerCapture?.(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, px: xf.x, py: xf.y };
  };
  const onMove = (e: RPointerEvent) => {
    const d = drag.current;
    if (d) setXf((p) => (p ? { ...p, x: d.px + e.clientX - d.x, y: d.py + e.clientY - d.y } : p));
  };
  const onUp = () => {
    drag.current = null;
  };

  const mat = useMemo(() => (fmt === "mat" || unityMatRep(view.analysis) ? readUnityMat(unityMatRep(view.analysis)?.facts) : null), [fmt, view.analysis]);
  const known = rv ? sizeLabel(rv) : null;
  // A frame that fails keeps the previous picture; only a scrubber with no picture at all reports it.
  const frameFailed = !!scrub && scrub.url === null && scrub.failed.has(scrub.index);
  const problem = v.problem ?? (!rv ? "No rendering is available for this file." : failed || frameFailed ? "The preview could not be rendered." : null);
  const readout = timed
    ? !natural && !frameFailed
      ? "Rendering…"
      : [known, scrub ? `frame ${scrub.size} px` : null].filter(Boolean).join(" · ")
    : !natural && !failed && rv
      ? "Rendering…"
      : [known, src ? `render ${src.size} px` : null].filter(Boolean).join(" · ");

  return (
    <div
      ref={hostRef}
      className={`absolute inset-0 overflow-hidden ${BG_CLASS[bg]}`}
      data-viewer="raster"
      data-format={fmt}
      data-view-size={src?.size ?? ""}
      data-frame-size={scrub?.size ?? ""}
      data-shown-frame={scrub && scrub.shown !== null ? scrub.timeline.sample[scrub.shown] : ""}
      tabIndex={scrub ? 0 : undefined}
      onKeyDown={scrub?.onKeyDown}
      data-zoom={xf ? xf.zoom.toFixed(3) : ""}
      data-loaded={natural ? "1" : "0"}
      onWheel={onWheel}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
      onDoubleClick={fit}
      style={{ cursor: "grab", touchAction: "none", outline: "none" }}
    >
      {imageUrl && !failed && (
        <img
          src={imageUrl}
          alt=""
          draggable={false}
          data-testid="raster-image"
          onLoad={(e) => {
            const im = e.currentTarget;
            setNatural({ w: im.naturalWidth, h: im.naturalHeight });
          }}
          // A frame was already decoded by the scrubber's loader before it is shown.
          onError={() => !timed && setFailed(true)}
          className="pointer-events-none absolute max-w-none select-none"
          style={base && xf ? { left: xf.x, top: xf.y, width: base.w * xf.zoom, height: base.h * xf.zoom } : { visibility: "hidden" }}
        />
      )}
      <div className="absolute top-9 right-2 flex items-center gap-0.5 rounded-[7px] bg-bg/75 p-0.5 backdrop-blur-sm" onPointerDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
        <ToolButton label="Zoom out" disabled={!xf} onClick={() => zoomBy(0.8)}><Minus size={13} /></ToolButton>
        <span className="w-11 text-center text-[11px] text-fg-muted tabular-nums" data-testid="raster-zoom">{xf ? zoomLabel(xf.zoom) : "–"}</span>
        <ToolButton label="Zoom in" disabled={!xf} onClick={() => zoomBy(1.25)}><Plus size={13} /></ToolButton>
        <ToolButton label="Fit to view" disabled={!base} onClick={fit}><Maximize size={13} /></ToolButton>
        <ToolButton label="Actual size (1:1)" disabled={!xf} onClick={() => zoomBy("one")}>1:1</ToolButton>
        <ToolButton label="Background" onClick={() => setBg(NEXT_BG[bg])}><Square size={13} fill={bg === "white" ? "currentColor" : "none"} /></ToolButton>
      </div>
      <div className="absolute right-2 bottom-2 left-2 flex flex-col gap-1" onPointerDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onWheel={(e) => scrub && e.stopPropagation()}>
        {problem && <Notice>{problem}</Notice>}
        {scrub && <SwfScrubber scrub={scrub} />}
        <div className="flex items-center gap-1">
          <div className="min-w-0 truncate rounded-[6px] bg-bg/75 px-2 py-1 text-[10.5px] text-fg-muted tabular-nums backdrop-blur-sm" data-testid="raster-readout">
            {readout}
          </div>
        </div>
      </div>
      {mat && extras && createPortal(<MaterialTable facts={mat} />, extras)}
    </div>
  );
}
