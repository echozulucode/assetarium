// The preview area at the top of the detail panel. The real viewers (three.js model viewer,
// image/sheet slicer, audio player, font sample) live in src/viewers/** (WP-63); this file frames
// them and falls back to the asset's thumbnail when there is no viewer for the kind.
import { Box } from "lucide-react";
import { useState } from "react";
import type { AssetView } from "../api/types";
import { backend } from "../app/backendRef";
import { useApp } from "../stores/appStore";
import { cardCache } from "../stores/cardCache";
import { AssetViewer, hasViewer } from "../viewers/AssetViewer";
import { KindIcon } from "./KindIcon";

export function ViewerSlot({ view }: { view: AssetView }) {
  const bg = useApp((s) => s.settings?.background ?? "checker");
  const card = cardCache.byId(view.detail.id);
  const src = card ? backend().thumbnailUrl(card, 512) : null;
  const [extras, setExtras] = useState<HTMLDivElement | null>(null);
  const live = hasViewer(view.viewer.kind);
  const surface = view.detail.media === "image" ? (bg === "checker" ? "checkerboard" : bg === "white" ? "bg-white" : "bg-[var(--viewer-dark)]") : "bg-[var(--viewer-dark)]";
  return (
    <>
    <div className={`relative flex aspect-[4/3] w-full items-center justify-center overflow-hidden rounded-[10px] border border-line ${surface}`} data-viewer-kind={view.viewer.kind}>
      {live ? <AssetViewer view={view} extras={extras} /> : src ? <img src={src} alt="" draggable={false} className="pointer-events-none h-full w-full object-contain p-[8%]" style={{ imageRendering: view.viewer.kind === "image" || view.viewer.kind === "sheet" ? "pixelated" : "auto" }} /> : <Box size={36} className="text-fg-subtle" />}
      <span className="absolute top-2 left-2 flex h-6 items-center gap-1.5 rounded-[6px] bg-bg/75 px-2 text-[11px] font-medium text-fg-muted backdrop-blur-sm">
        <KindIcon kind={view.detail.kind} media={view.detail.media} size={12} />
        {view.viewer.kind === "none" ? view.detail.kind : view.viewer.kind}
        {view.viewer.format ? ` · ${view.viewer.format.toUpperCase()}` : ""}
      </span>
      {!live && view.viewer.problem && <span className="absolute right-2 bottom-2 left-2 rounded-[6px] bg-bg/85 px-2 py-1 text-[11.5px] text-warning">{view.viewer.problem}</span>}
    </div>
    <div ref={setExtras} />
    </>
  );
}
