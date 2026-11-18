// The detail panel's preview: picks the viewer for `view.viewer.kind`. Mounted by ViewerSlot.
import type { AssetView } from "../api/types";
import { AudioViewer } from "./audio/AudioViewer";
import { FontViewer } from "./font/FontViewer";
import { ImageViewer } from "./image/ImageViewer";
import { ModelViewer } from "./model/ModelViewer";

export function hasViewer(kind: AssetView["viewer"]["kind"]): boolean {
  return kind !== "none";
}

/** `extras` is a DOM node below the viewer box where the sheet slicer renders its controls. */
export function AssetViewer({ view, extras }: { view: AssetView; extras: HTMLElement | null }) {
  const v = view.viewer;
  // Remount per asset and representation so each viewer starts clean and disposes what it held.
  const key = `${view.detail.id}:${v.format ?? ""}:${v.main?.packPath ?? ""}`;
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
    default:
      return null;
  }
}
