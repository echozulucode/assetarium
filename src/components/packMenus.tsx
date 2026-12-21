// Pack and folder context menus (contract v5 §19.27.5, features/app/context_menus.feature):
// the folder tree, the pack filter and the Packs list all offer the same pack actions. Remove
// pack is last and set apart; it deletes nothing (§19.27.1).
import { ClipboardList, Copy, Filter, FolderSearch, Link2, PackageMinus, Pencil, RefreshCcwDot, Scale, Sparkles } from "lucide-react";
import { errorMessage } from "../api/errors";
import type { FilterSpec } from "../api/types";
import { backend } from "../app/backendRef";
import { copyText } from "../app/commands";
import { useDialogs } from "../app/dialogs";
import { useSearch } from "../stores/searchStore";
import { toast } from "../stores/uiStore";
import type { MenuEntry } from "./Menu";

/** What a menu needs to know about a pack (PackDto or PackInfo). */
export interface PackRef {
  pack: string;
  title: string;
  /** The pack's folder is on this machine. */
  available: boolean;
  /** A staged update waits for review (PackInfo only). */
  staged?: string | null;
}

function setPackFilter(pack: string, folder: string | null) {
  const s = useSearch.getState();
  const f: FilterSpec = { ...s.filters, packs: [pack], folder };
  s.setFilters(f);
}

async function reveal(pack: string, folder: string) {
  try {
    await backend().revealFolder(pack, folder);
  } catch (e) {
    toast.error("Could not show the folder", errorMessage(e));
  }
}

async function copyFolderPath(pack: string, folder: string) {
  try {
    await copyText(await backend().folderPath(pack, folder), "folder path");
  } catch (e) {
    toast.error("Could not copy the folder path", errorMessage(e));
  }
}

async function refresh(pack: string) {
  try {
    await backend().refreshPack(pack);
    toast.info(`Analyzing ${pack}`, "Thumbnails and classification follow; finished work is skipped.");
  } catch (e) {
    toast.error("Could not start the work", errorMessage(e));
  }
}

export function packMenuItems(p: PackRef): MenuEntry[] {
  const desktop = backend().kind === "tauri";
  const d = useDialogs.getState();
  return [
    { type: "heading", id: "h", label: p.title },
    { id: "filter", label: "Show only this pack", icon: <Filter size={15} />, onSelect: () => setPackFilter(p.pack, null) },
    {
      id: "reveal",
      label: "Show in Explorer",
      icon: <FolderSearch size={15} />,
      disabled: !desktop || !p.available,
      secondary: !desktop ? "desktop app" : !p.available ? "folder not here" : undefined,
      onSelect: () => void reveal(p.pack, ""),
    },
    { id: "copy-path", label: "Copy folder path", icon: <Link2 size={15} />, disabled: !p.available, onSelect: () => void copyFolderPath(p.pack, "") },
    { id: "copy-id", label: "Copy pack ID", icon: <Copy size={15} />, onSelect: () => void copyText(p.pack, "pack ID") },
    { type: "separator", id: "s1" },
    { id: "edit", label: "Edit details…", icon: <Pencil size={15} />, onSelect: () => d.openEditPack(p.pack) },
    { id: "license", label: "Licence…", icon: <Scale size={15} />, onSelect: () => d.openLicense(p.pack, p.title) },
    p.staged
      ? { id: "review", label: `Review staged ${p.staged}…`, icon: <ClipboardList size={15} />, onSelect: () => d.openUpdate(p.pack) }
      : { id: "update", label: "Update…", icon: <RefreshCcwDot size={15} />, onSelect: () => d.openUpdate(p.pack) },
    { id: "run", label: "Analyze and render thumbnails", icon: <Sparkles size={15} />, disabled: !p.available, secondary: p.available ? undefined : "folder not here", onSelect: () => void refresh(p.pack) },
    { type: "separator", id: "s2" },
    { id: "remove", label: "Remove pack…", icon: <PackageMinus size={15} />, danger: true, onSelect: () => d.openRemovePack(p.pack) },
  ];
}

export function folderMenuItems(pack: string, folder: string, available: boolean): MenuEntry[] {
  const desktop = backend().kind === "tauri";
  return [
    { type: "heading", id: "h", label: folder.split("/").pop() || folder },
    { id: "filter", label: "Show only this folder", icon: <Filter size={15} />, onSelect: () => setPackFilter(pack, folder) },
    {
      id: "reveal",
      label: "Show in Explorer",
      icon: <FolderSearch size={15} />,
      disabled: !desktop || !available,
      secondary: !desktop ? "desktop app" : !available ? "folder not here" : undefined,
      onSelect: () => void reveal(pack, folder),
    },
    { id: "copy-path", label: "Copy folder path", icon: <Link2 size={15} />, disabled: !available, onSelect: () => void copyFolderPath(pack, folder) },
  ];
}
