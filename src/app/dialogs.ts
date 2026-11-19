// Modal dialogs opened from several places (detail panel, selection toolbar, context menu, menus).
import { create } from "zustand";
import type { AssetId } from "../api/types";

interface Dialogs {
  /** Assets the import dialog acts on; null = closed. */
  importIds: AssetId[] | null;
  openImport(ids: AssetId[]): void;
  closeImport(): void;

  // Catalog management (WP-68).
  /** Add-pack dialog: the folder to start from ("" = none yet); null = closed. */
  addPack: { dir: string } | null;
  openAddPack(dir?: string): void;
  closeAddPack(): void;
  packsOpen: boolean;
  openPacks(): void;
  closePacks(): void;
  newCatalogOpen: boolean;
  openNewCatalog(): void;
  closeNewCatalog(): void;

  // Pack update and the CLI (WP-69).
  /** Update-pack dialog: the pack (null = choose one) and a folder to start from; null = closed. */
  update: { pack: string | null; dir: string } | null;
  openUpdate(pack?: string | null, dir?: string): void;
  closeUpdate(): void;
  /** Add-pack dialog opens in "older release from a hash listing" mode. */
  addPackListing: boolean;
  openAddPackListing(): void;
  cliOpen: boolean;
  openCli(): void;
  closeCli(): void;
}

export const useDialogs = create<Dialogs>((set) => ({
  importIds: null,
  openImport: (ids) => set({ importIds: ids.length ? [...ids] : null }),
  closeImport: () => set({ importIds: null }),

  addPack: null,
  openAddPack: (dir = "") => set({ addPack: { dir }, addPackListing: false, packsOpen: false }),
  closeAddPack: () => set({ addPack: null }),
  packsOpen: false,
  openPacks: () => set({ packsOpen: true }),
  closePacks: () => set({ packsOpen: false }),
  newCatalogOpen: false,
  openNewCatalog: () => set({ newCatalogOpen: true }),
  closeNewCatalog: () => set({ newCatalogOpen: false }),

  update: null,
  openUpdate: (pack = null, dir = "") => set({ update: { pack, dir }, packsOpen: false }),
  closeUpdate: () => set({ update: null }),
  addPackListing: false,
  openAddPackListing: () => set({ addPack: { dir: "" }, addPackListing: true, packsOpen: false }),
  cliOpen: false,
  openCli: () => set({ cliOpen: true }),
  closeCli: () => set({ cliOpen: false }),
}));
