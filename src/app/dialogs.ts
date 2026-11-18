// Modal dialogs opened from several places (detail panel, selection toolbar, context menu).
import { create } from "zustand";
import type { AssetId } from "../api/types";

interface Dialogs {
  /** Assets the import dialog acts on; null = closed. */
  importIds: AssetId[] | null;
  openImport(ids: AssetId[]): void;
  closeImport(): void;
}

export const useDialogs = create<Dialogs>((set) => ({
  importIds: null,
  openImport: (ids) => set({ importIds: ids.length ? [...ids] : null }),
  closeImport: () => set({ importIds: null }),
}));
