import type { ReactNode } from "react";
import { create } from "zustand";

export type ToastKind = "success" | "error" | "info";

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
  detail?: string;
}

export interface AssetMenuState {
  x: number;
  y: number;
  /** Asset IDs the menu acts on (the selection, ordered). */
  ids: string[];
  primary: string;
}

/** Any other context menu (contract v5 §19.27.5): packs, folders, text fields, the viewer. The
 *  items are built by the caller; one host renders them. */
export interface ContextMenuState {
  x: number;
  y: number;
  label: string;
  /** `MenuEntry[]` from components/Menu (kept loose here to avoid an import cycle). */
  items: unknown[];
  minWidth?: number;
  /** Optional element rendered before the items (not used yet). */
  header?: ReactNode;
}

interface UiState {
  toasts: Toast[];
  menu: AssetMenuState | null;
  contextMenu: ContextMenuState | null;
  /** Number of open popovers (menus/dialogs) that own the keyboard. */
  popovers: number;
  facetsOpen: boolean;
  detailOpen: boolean;

  pushToast(kind: ToastKind, message: string, detail?: string): void;
  dismissToast(id: number): void;
  openAssetMenu(m: AssetMenuState): void;
  closeMenu(): void;
  openContextMenu(m: ContextMenuState): void;
  closeContextMenu(): void;
  popoverOpened(): void;
  popoverClosed(): void;
  setFacetsOpen(open: boolean): void;
  setDetailOpen(open: boolean): void;
}

let toastSeq = 0;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export const useUi = create<UiState>((set, get) => ({
  toasts: [],
  menu: null,
  contextMenu: null,
  popovers: 0,
  facetsOpen: true,
  detailOpen: true,

  pushToast(kind, message, detail) {
    const id = ++toastSeq;
    set((s) => ({ toasts: [...s.toasts.slice(-3), { id, kind, message, detail }] }));
    timers.set(id, setTimeout(() => get().dismissToast(id), kind === "error" ? 5200 : 2400));
  },
  dismissToast(id) {
    const t = timers.get(id);
    if (t) clearTimeout(t);
    timers.delete(id);
    set((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));
  },
  openAssetMenu(m) {
    set({ menu: m, contextMenu: null });
  },
  openContextMenu(m) {
    set({ contextMenu: m, menu: null });
  },
  closeContextMenu() {
    set({ contextMenu: null });
  },
  closeMenu() {
    set({ menu: null });
  },
  popoverOpened() {
    set((s) => ({ popovers: s.popovers + 1 }));
  },
  popoverClosed() {
    set((s) => ({ popovers: Math.max(0, s.popovers - 1) }));
  },
  setFacetsOpen(open) {
    set({ facetsOpen: open });
  },
  setDetailOpen(open) {
    set({ detailOpen: open });
  },
}));

export const toast = {
  success: (m: string, d?: string) => useUi.getState().pushToast("success", m, d),
  error: (m: string, d?: string) => useUi.getState().pushToast("error", m, d),
  info: (m: string, d?: string) => useUi.getState().pushToast("info", m, d),
};
