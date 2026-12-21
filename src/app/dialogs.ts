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

  // Pack management (contract v5 §19.27, WP-78).
  /** Remove-pack confirmation for this pack; null = closed. */
  removePack: string | null;
  openRemovePack(pack: string): void;
  closeRemovePack(): void;
  /** Edit-pack dialog for this pack; null = closed. */
  editPack: string | null;
  openEditPack(pack: string): void;
  closeEditPack(): void;
  /** Licence dialog opened from a menu, outside the Packs dialog; null = closed. */
  licensePack: { pack: string; title: string } | null;
  openLicense(pack: string, title: string): void;
  closeLicense(): void;
  /** Full-screen preview of this asset (§19.27.5); null = closed. */
  previewId: AssetId | null;
  openPreview(id: AssetId): void;
  closePreview(): void;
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

  removePack: null,
  openRemovePack: (pack) => set({ removePack: pack, packsOpen: false }),
  closeRemovePack: () => set({ removePack: null }),
  editPack: null,
  openEditPack: (pack) => set({ editPack: pack, packsOpen: false }),
  closeEditPack: () => set({ editPack: null }),
  licensePack: null,
  openLicense: (pack, title) => set({ licensePack: { pack, title }, packsOpen: false }),
  closeLicense: () => set({ licensePack: null }),
  previewId: null,
  openPreview: (id) => set({ previewId: id }),
  closePreview: () => set({ previewId: null }),
}));
