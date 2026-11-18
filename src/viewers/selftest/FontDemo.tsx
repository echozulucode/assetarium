import type { AssetView } from "../../api/types";
import { ViewerSlot } from "../../components/ViewerSlot";

/** `/#/selftest/font-demo`: the font viewer on a fabricated asset, for the mock backend (which has no font assets). */
const view = {
  detail: { id: "ast_demo0000", name: "Demo font", kind: "font", media: "font" },
  viewer: { kind: "font", format: "ttf", main: { rel: "demo.ttf", packPath: "demo/demo.ttf", size: 1 }, files: [], rig: null, clips: [], width: null, height: null, grid: null, durationMs: null, problem: null },
} as unknown as AssetView;

export function FontDemo() {
  return (
    <div className="p-6">
      <div className="w-[316px]">
        <ViewerSlot view={view} />
      </div>
    </div>
  );
}
