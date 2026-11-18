import type { AssetView } from "../../api/types";
import { FontViewer } from "../font/FontViewer";

/** `/#/selftest/font-demo`: the font viewer on a fabricated asset, for the mock backend (which has no font assets). */
const view = {
  detail: { id: "ast_demo0000", name: "Demo font" },
  viewer: { kind: "font", format: "ttf", main: { rel: "demo.ttf", packPath: "demo/demo.ttf", size: 1 }, files: [], rig: null, clips: [], width: null, height: null, grid: null, durationMs: null, problem: null },
} as unknown as AssetView;

export function FontDemo() {
  return (
    <div className="p-6">
      <div className="relative aspect-[4/3] w-[316px] overflow-hidden rounded-[10px] border border-line bg-[var(--viewer-dark)]" data-viewer-kind="font">
        <FontViewer view={view} />
      </div>
    </div>
  );
}
