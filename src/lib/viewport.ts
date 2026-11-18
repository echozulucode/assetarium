// The lists `set_viewport` receives: visible cards first (P0), then nearby (P1). The asset shown in
// the detail panel is always visible, wherever the grid is scrolled (WP-65 L2): its 512 px
// thumbnail would otherwise be dropped from the pool's queue when the grid moves on.
import type { AssetId } from "../api/types";

export function viewportLists(visible: AssetId[], nearby: AssetId[], shown: AssetId | null): { visible: AssetId[]; nearby: AssetId[] } {
  if (!shown) return { visible, nearby };
  return {
    visible: visible.includes(shown) ? visible : [shown, ...visible],
    nearby: nearby.filter((id) => id !== shown),
  };
}
