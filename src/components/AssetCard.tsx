import { Bone, CircleOff, Hash, ImageOff, Play, TextQuote, Heading, AlignLeft, Route } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import { backend } from "../app/backendRef";
import { dragAssets } from "../app/commands";
import { focusGrid } from "../app/focus";
import type { GridLayout } from "../lib/gridMath";
import { dragIds } from "../lib/selection";
import { THUMB_RETRY_MS, retryUrl } from "../lib/thumbRetry";
import { useCard } from "../stores/cardCache";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { KindIcon } from "./KindIcon";
import { TITLE_MAX, clipText, clipTitle } from "../lib/format";

const DRAG_THRESHOLD = 5;
/** A thumbnail that loads within this long appears without the fade. */
const FADE_AFTER_MS = 120;

const MATCH: Record<string, { label: string; icon: typeof TextQuote }> = {
  path: { label: "matched path", icon: Route },
  title: { label: "matched pack title", icon: Heading },
  tag: { label: "matched tag", icon: TextQuote },
  desc: { label: "matched description", icon: AlignLeft },
  id: { label: "matched ID", icon: Hash },
};

/** Thumbnail request size: the smallest of 128/256/512 that covers the card at this pixel ratio. */
export function thumbSizeFor(cardWidth: number): number {
  const px = cardWidth * (typeof window === "undefined" ? 1 : window.devicePixelRatio || 1);
  return px <= 128 ? 128 : px <= 256 ? 256 : 512;
}

interface Props {
  pos: number;
  row: number;
  layout: GridLayout;
}

export const AssetCard = memo(function AssetCard({ pos, row, layout }: Props) {
  const card = useCard(row);
  const selected = useSelection((s) => (card ? s.selected.has(card.id) : false));
  const focused = useSelection((s) => s.focus === pos);
  const [failed, setFailed] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<string | null>(null);
  /** The base URL whose second attempt is due or running (L2: one retry after `Retry-After`). */
  const [retrying, setRetrying] = useState<{ base: string; due: boolean } | null>(null);
  /** The last image that loaded, kept on screen while a new URL of the same asset loads (H1). */
  const [shown, setShown] = useState<{ id: string; src: string } | null>(null);
  const retryTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const drag = useRef<{ x: number; y: number; started: boolean } | null>(null);
  const suppressClick = useRef(false);
  useEffect(() => () => {
    if (retryTimer.current) clearTimeout(retryTimer.current);
  }, []);

  const base = card ? backend().thumbnailUrl(card, thumbSizeFor(layout.cardWidth)) : null;
  const src = base !== null && retrying?.base === base && retrying.due ? (retryUrl(base) ?? base) : base;
  const isLoaded = src !== null && loaded === src;
  // Fade in only a thumbnail that took a while; a cached one appears at once, so the frames
  // after a search do not animate dozens of images (WP-66).
  const requested = useRef<{ src: string | null; at: number }>({ src: null, at: 0 });
  if (requested.current.src !== src) requested.current = { src, at: performance.now() };
  const [fade, setFade] = useState(false);
  const isFailed = src !== null && failed === src;
  const waiting = base !== null && retrying?.base === base && !retrying.due;
  const previous = card && shown && shown.id === card.id && shown.src !== src && !isLoaded && !isFailed ? shown.src : null;
  const onImgError = () => {
    if (src === null || base === null) return;
    const second = retryUrl(base);
    if (retrying?.base === base || second === null) {
      setFailed(src);
      return;
    }
    setRetrying({ base, due: false });
    if (retryTimer.current) clearTimeout(retryTimer.current);
    retryTimer.current = setTimeout(() => setRetrying((r) => (r && r.base === base ? { base, due: true } : r)), THUMB_RETRY_MS);
  };

  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0 || !card) return;
    suppressClick.current = false;
    drag.current = { x: e.clientX, y: e.clientY, started: false };
    const move = (ev: PointerEvent) => {
      const d = drag.current;
      if (!d || d.started) return;
      if (Math.hypot(ev.clientX - d.x, ev.clientY - d.y) > DRAG_THRESHOLD) {
        d.started = true;
        suppressClick.current = true;
        cleanup();
        // Native drag-out exists only in the desktop app; elsewhere the gesture is just ignored.
        if (backend().kind !== "tauri") return;
        const sel = useSelection.getState();
        if (!sel.selected.has(card.id)) void sel.click(pos, { ctrl: false, shift: false });
        void dragAssets(dragIds(useSelection.getState(), card.id));
      }
    };
    const up = () => cleanup();
    const cleanup = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("blur", up);
      if (drag.current && !drag.current.started) drag.current = null;
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("blur", up);
  };

  const onClick = (e: React.MouseEvent) => {
    if (suppressClick.current) {
      suppressClick.current = false;
      return;
    }
    void useSelection.getState().click(pos, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey });
    focusGrid();
  };

  const onDoubleClick = (e: React.MouseEvent) => {
    if (e.ctrlKey || e.shiftKey || e.metaKey) return;
    useUi.getState().setDetailOpen(true);
  };

  const onContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    if (!card) return;
    const sel = useSelection.getState();
    sel.context(pos);
    focusGrid();
    useUi.getState().openAssetMenu({ x: e.clientX, y: e.clientY, ids: useSelection.getState().ids(), primary: card.id });
  };

  const match = card?.matchField && MATCH[card.matchField] ? MATCH[card.matchField] : null;
  const removed = card?.status === "tombstoned";

  return (
    <div
      role="gridcell"
      aria-selected={selected}
      data-pos={pos}
      data-asset-id={card?.id}
      data-ready={card ? "1" : "0"}
      title={card ? clipTitle(`${clipText(card.name, TITLE_MAX - 80)}\n${clipText(card.handle, 64)}`) : undefined}
      onPointerDown={onPointerDown}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
      onContextMenu={onContextMenu}
      onDragStart={(e) => e.preventDefault()}
      className={[
        "group relative flex shrink-0 flex-col rounded-[10px] p-1 transition-[background-color,box-shadow] duration-150",
        selected ? "bg-accent-soft shadow-[inset_0_0_0_1.5px_var(--accent)]" : focused ? "shadow-[inset_0_0_0_1px_var(--border-strong)] hover:bg-surface-2" : "hover:bg-surface-2",
        removed ? "opacity-55" : "",
      ].join(" ")}
      style={{ width: layout.cardWidth, height: layout.cardHeight }}
    >
      <div className="relative flex shrink-0 items-center justify-center overflow-hidden rounded-[7px] bg-tile transition-colors duration-150 group-hover:bg-tile-hover" style={{ height: layout.thumbHeight - 8 }}>
        {card && !isLoaded && !isFailed && !previous && <div className="skeleton-still absolute inset-[24%] rounded-[8px] bg-tile-hover" />}
        {previous && <img src={previous} alt="" draggable={false} className="pointer-events-none absolute inset-0 h-full w-full object-contain p-[10%]" />}
        {src && !isFailed && !waiting && (
          <img
            key={src}
            src={src}
            alt=""
            draggable={false}
            decoding="async"
            onLoad={() => {
              setFade(performance.now() - requested.current.at > FADE_AFTER_MS);
              setLoaded(src);
              if (card) setShown({ id: card.id, src });
            }}
            onError={onImgError}
            className={`pointer-events-none relative h-full w-full object-contain p-[10%] ${fade ? "transition-opacity duration-150" : ""}`}
            style={{ opacity: isLoaded ? 1 : 0 }}
          />
        )}
        {isFailed && (
          <span className="flex flex-col items-center gap-1 text-[11px] text-fg-subtle">
            <ImageOff size={18} strokeWidth={1.6} />
            No thumbnail
          </span>
        )}
        {card && (
          <>
            <span className="absolute top-1.5 left-1.5 flex h-[20px] w-[20px] items-center justify-center rounded-[6px] bg-bg/70 text-fg-muted backdrop-blur-sm" title={card.kind}>
              <KindIcon kind={card.kind} media={card.media} size={12} />
            </span>
            {(card.rigged || card.animated) && (
              <span className="absolute right-1.5 bottom-1.5 flex gap-1">
                {card.rigged && (
                  <span className="flex h-[18px] w-[18px] items-center justify-center rounded-[5px] bg-bg/70 text-fg-muted" title="Rigged">
                    <Bone size={11} />
                  </span>
                )}
                {card.animated && (
                  <span className="flex h-[18px] w-[18px] items-center justify-center rounded-[5px] bg-bg/70 text-fg-muted" title="Animated">
                    <Play size={10} />
                  </span>
                )}
              </span>
            )}
            {removed && (
              <span className="absolute top-1.5 right-1.5 flex items-center gap-1 rounded-[5px] bg-bg/80 px-1.5 py-0.5 text-[10.5px] text-warning">
                <CircleOff size={10} /> removed
              </span>
            )}
          </>
        )}
      </div>
      <div className="flex min-w-0 flex-1 flex-col justify-center px-1.5">
        {card ? (
          <>
            <div className="truncate text-[12.5px] leading-[18px] font-medium text-fg">{clipText(card.name)}</div>
            {match ? (
              <div className="flex min-w-0 items-center gap-1 text-[11px] leading-4 text-accent" title={match.label}>
                <match.icon size={11} strokeWidth={2.2} className="shrink-0 opacity-80" />
                <span className="truncate">{match.label}</span>
              </div>
            ) : (
              <div className="flex min-w-0 items-center justify-between gap-2 text-[11px] leading-4 text-fg-subtle">
                <span className="truncate">{clipText(card.subpack ? `${card.pack} / ${card.subpack}` : card.pack)}</span>
                <span className="shrink-0 uppercase tracking-wide">{clipText(card.formats.slice(0, 2).join(" "), 16)}</span>
              </div>
            )}
          </>
        ) : (
          <>
            <div className="skeleton-still my-[5px] h-2 w-2/3 rounded-full bg-tile" />
            <div className="skeleton-still h-1.5 w-1/3 rounded-full bg-tile" />
          </>
        )}
      </div>
    </div>
  );
});
