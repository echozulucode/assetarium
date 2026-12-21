import { Copy, Download, FolderSearch, Hash, Info, Link2, Maximize2, X } from "lucide-react";
import { useMemo } from "react";
import { backend } from "../app/backendRef";
import { copyPaths, copyText, revealAsset } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { formatCount, modKey } from "../lib/format";
import { cardCache } from "../stores/cardCache";
import { useSelection } from "../stores/selectionStore";
import { useUi } from "../stores/uiStore";
import { Menu, type MenuEntry } from "./Menu";

export function AssetContextMenu() {
  const menu = useUi((s) => s.menu);
  const close = useUi((s) => s.closeMenu);
  const at = useMemo(() => (menu ? { x: menu.x, y: menu.y } : null), [menu]);
  if (!menu || !at) return null;
  return <Menu at={at} items={buildItems(menu.ids, menu.primary)} onClose={close} minWidth={244} label="Asset actions" />;
}

export function buildItems(ids: string[], primary: string): MenuEntry[] {
  const desktop = backend().kind === "tauri";
  if (ids.length > 1) {
    return [
      { type: "heading", id: "h", label: `${formatCount(ids.length)} assets selected` },
      { id: "paths", label: "Copy paths", icon: <Link2 size={15} />, shortcut: `${modKey}+C`, onSelect: () => void copyPaths(ids) },
      { id: "import", label: "Import into project…", icon: <Download size={15} />, onSelect: () => useDialogs.getState().openImport(ids) },
      { id: "details", label: "Show details", icon: <Info size={15} />, onSelect: () => useUi.getState().setDetailOpen(true) },
      { type: "separator", id: "s1" },
      { id: "clear", label: "Clear selection", icon: <X size={15} />, shortcut: "Esc", onSelect: () => useSelection.getState().clear() },
    ];
  }
  const id = ids[0] ?? primary;
  const card = cardCache.byId(id);
  return [
    // Full-screen preview (contract v5 §19.27.5).
    { id: "preview", label: "Open preview", icon: <Maximize2 size={15} />, shortcut: "Shift+Enter", onSelect: () => useDialogs.getState().openPreview(id) },
    { type: "separator", id: "sp" },
    { id: "path", label: "Copy path", icon: <Link2 size={15} />, shortcut: `${modKey}+C`, onSelect: () => void copyPaths([id]) },
    { id: "handle", label: "Copy handle", icon: <Copy size={15} />, disabled: !card, onSelect: () => card && void copyText(card.handle, "handle") },
    { id: "id", label: "Copy ID", icon: <Hash size={15} />, onSelect: () => void copyText(id, "asset ID") },
    { type: "separator", id: "s0" },
    { id: "reveal", label: "Show in Explorer", icon: <FolderSearch size={15} />, disabled: !desktop, secondary: desktop ? undefined : "desktop app", onSelect: () => void revealAsset(id) },
    { id: "import", label: "Import into project…", icon: <Download size={15} />, onSelect: () => useDialogs.getState().openImport([id]) },
    { type: "separator", id: "s1" },
    { id: "details", label: "Show details", icon: <Info size={15} />, shortcut: "Enter", onSelect: () => useUi.getState().setDetailOpen(true) },
  ];
}
