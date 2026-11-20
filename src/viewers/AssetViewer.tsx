// The detail panel's preview: picks the viewer for `view.viewer.kind`. Mounted by ViewerSlot.
import type { AssetView } from "../api/types";
import { AudioViewer } from "./audio/AudioViewer";
import { FontViewer } from "./font/FontViewer";
import { ImageViewer } from "./image/ImageViewer";
import { ModelViewer } from "./model/ModelViewer";
import { RasterViewer } from "./raster/RasterViewer";

export function hasViewer(kind: AssetView["viewer"]["kind"]): boolean {
  return kind !== "none";
}

/** `extras` is a DOM node below the viewer box where the sheet slicer renders its controls. */
export function AssetViewer({ view, extras }: { view: AssetView; extras: HTMLElement | null }) {
  const v = view.viewer;
  // Remount per asset and representation so each viewer starts clean and disposes what it held.
  const key = `${view.detail.id}:${v.format ?? ""}:${v.main?.packPath ?? ""}:${v.view?.version ?? ""}`;
  switch (v.kind) {
    case "model":
      return <ModelViewer key={key} view={view} />;
    case "image":
    case "sheet":
      return <ImageViewer key={key} view={view} extras={extras} />;
    case "audio":
      return <AudioViewer key={key} view={view} />;
    case "font":
      return <FontViewer key={key} view={view} />;
    // SVG, SWF, TMX, DXF, MAT: rendered PNGs only (contract v5 §19.25.4); TSX is a `sheet`.
    case "raster":
      return <RasterViewer key={key} view={view} extras={extras} />;
    default:
      return null;
  }
}
