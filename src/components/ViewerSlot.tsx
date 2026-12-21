// The preview area at the top of the detail panel. The real viewers (three.js model viewer,
// image/sheet slicer, audio player, font sample) live in src/viewers/** (WP-63); this file frames
// them and falls back to the asset's thumbnail when there is no viewer for the kind.
import { Box, Maximize2 } from "lucide-react";
import { useState } from "react";
import type { AssetView } from "../api/types";
import { backend } from "../app/backendRef";
import { useDialogs } from "../app/dialogs";
import { useUi } from "../stores/uiStore";
import { useApp } from "../stores/appStore";
import { cardCache } from "../stores/cardCache";
import { AssetViewer, hasViewer, previewable } from "../viewers/AssetViewer";
import { KindIcon } from "./KindIcon";

/** The badge's format (contract v5 §19.25.8 item 5): the viewer's representation, or, when the
 *  viewer names none (raster views, TSX sheets, no viewer), the format of the asset's main file:
 *  its first representation (preference order), else the extension of the viewer's main file. */
export function badgeFormat(view: AssetView): string | null {
  if (view.viewer.format) return view.viewer.format;
  const rep = view.detail.reps[0]?.format;
  if (rep) return rep;
  const name = view.viewer.main?.rel.split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 && dot < name.length - 1 ? name.slice(dot + 1).toLowerCase() : null;
}

export function ViewerSlot({ view }: { view: AssetView }) {
  const bg = useApp((s) => s.settings?.background ?? "checker");
  const card = cardCache.byId(view.detail.id);
  const src = card ? backend().thumbnailUrl(card, 512) : null;
  const [extras, setExtras] = useState<HTMLDivElement | null>(null);
  // While the full-screen preview shows this asset, its viewer runs there only (§19.27.5).
  const inPreview = useDialogs((s) => s.previewId === view.detail.id);
  const live = hasViewer(view.viewer.kind) && !inPreview;
  const canPreview = previewable(view.viewer.kind);
  const surface = view.detail.media === "image" ? (bg === "checker" ? "checkerboard" : bg === "white" ? "bg-white" : "bg-[var(--viewer-dark)]") : "bg-[var(--viewer-dark)]";
  return (
    <>
    <div
      className={`relative flex aspect-[4/3] w-full items-center justify-center overflow-hidden rounded-[10px] border border-line ${surface}`}
      data-viewer-kind={view.viewer.kind}
      onContextMenu={(e) => {
        // The asset's actions, Open preview first (§19.27.5).
        e.preventDefault();
        useUi.getState().openAssetMenu({ x: e.clientX, y: e.clientY, ids: [view.detail.id], primary: view.detail.id });
      }}
    >
      {live ? <AssetViewer view={view} extras={extras} /> : src ? <img src={src} alt="" draggable={false} className="pointer-events-none h-full w-full object-contain p-[8%]" style={{ imageRendering: view.viewer.kind === "image" || view.viewer.kind === "sheet" ? "pixelated" : "auto" }} /> : <Box size={36} className="text-fg-subtle" />}
      <div className="absolute top-2 left-2 flex items-center gap-1">
        <span className="flex h-6 items-center gap-1.5 rounded-[6px] bg-bg/75 px-2 text-[11px] font-medium text-fg-muted backdrop-blur-sm">
          <KindIcon kind={view.detail.kind} media={view.detail.media} size={12} />
          {view.viewer.kind === "none" ? view.detail.kind : view.viewer.kind}
          {badgeFormat(view) ? ` · ${badgeFormat(view)!.toUpperCase()}` : ""}
        </span>
        {canPreview && (
          <button
            type="button"
            aria-label="Open full-screen preview (Shift+Enter)"
            title="Open full-screen preview (Shift+Enter)"
            onClick={() => useDialogs.getState().openPreview(view.detail.id)}
            className="focus-ring flex h-6 w-6 items-center justify-center rounded-[6px] bg-bg/75 text-fg-muted backdrop-blur-sm hover:text-fg"
            data-testid="open-preview"
          >
            <Maximize2 size={13} />
          </button>
        )}
      </div>
      {!live && view.viewer.problem && !inPreview && <span className="absolute right-2 bottom-2 left-2 rounded-[6px] bg-bg/85 px-2 py-1 text-[11.5px] text-warning">{view.viewer.problem}</span>}

    </div>
    <div ref={setExtras} />
    </>
  );
}
