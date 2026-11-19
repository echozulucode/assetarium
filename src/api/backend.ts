// The single seam between the UI and the backend (Iconarium pattern), contract v5 §19.5.3.
// Three implementations: tauri.ts (IPC + custom protocols), bridge.ts (HTTP to
// assetarium-bridge on 127.0.0.1:1430), mock.ts (in-browser fixtures for screenshots).
// Frozen by WP-40.
import type {
  AddPackRequest,
  AppEvent,
  AppState,
  AssetCard,
  AssetId,
  AssetView,
  CardsResponse,
  ClipSource,
  FacetCounts,
  FolderListing,
  GitInfo,
  ImportItem,
  InitCatalogResult,
  JobStatus,
  KitsResponse,
  PackFile,
  PackInfo,
  PackLocateResult,
  PackPreflight,
  ProjectDto,
  RelatedResponse,
  SearchQuery,
  SearchRows,
  Settings,
  SyncResult,
  TagRequest,
  TagResult,
  TaxonomyResponse,
} from "./types";

export type Unlisten = () => void;

export interface Backend {
  readonly kind: "tauri" | "bridge" | "mock";

  getAppState(): Promise<AppState>;
  setCatalog(dir: string): Promise<AppState>;
  /** Native folder picker (Tauri only; others reject with kind "unsupported"). */
  pickCatalog(): Promise<AppState | null>;
  updateSettings(patch: Partial<Settings>): Promise<Settings>;

  /** Ranked rows of the current snapshot. Rejects with kind "invalid" on a bad glob/regex. */
  search(q: SearchQuery): Promise<SearchRows>;
  facetCounts(q: SearchQuery): Promise<FacetCounts>;
  /** Rejects with kind "stale" when `generation` is no longer current: search again. */
  getCards(generation: number, rows: number[], query?: string): Promise<CardsResponse>;
  getAssetView(id: AssetId): Promise<AssetView>;
  listRelated(id: AssetId, mode: RelatedResponse["mode"], limit?: number): Promise<RelatedResponse>;
  compatibleClips(id: AssetId): Promise<ClipSource[]>;
  listTaxonomy(): Promise<TaxonomyResponse>;
  listKits(pack?: string): Promise<KitsResponse>;
  listFolders(pack: string, folder?: string): Promise<FolderListing>;
  setViewport(visible: AssetId[], nearby: AssetId[]): Promise<void>;

  /** Gallery thumbnail URL (rendered on demand by the backend). */
  thumbnailUrl(card: Pick<AssetCard, "id" | "thumbVersion">, size: number): string;
  /** URL of a pack file for the viewers (glTF resolves .bin/textures relative to it). */
  packUrl(file: PackFile): string;

  copyPaths(ids: AssetId[], format?: string): Promise<string>;
  /** Native drag-out (Tauri only). */
  startDrag(ids: AssetId[], format?: string): Promise<void>;
  /** Show in Explorer (Tauri only). */
  reveal(id: AssetId, format?: string): Promise<void>;
  listProjects(): Promise<ProjectDto[]>;
  importIntoProject(project: string, items: ImportItem[]): Promise<SyncResult>;
  tagAssets(req: TagRequest): Promise<TagResult>;
  startJob(job: JobStatus["job"]): Promise<JobStatus>;
  cancelJob(job: JobStatus["job"]): Promise<JobStatus>;

  onEvent(cb: (e: AppEvent) => void): Promise<Unlisten>;

  // Catalog management (WP-68). Write commands: the bridge serves them with --allow-writes.
  /** Native folder picker (Tauri only; others reject with kind "unsupported"): the path or null. */
  pickFolder(title?: string): Promise<string | null>;
  /** Bounded, read-only look at a folder before adding it as a pack. */
  preflightPack(dir: string): Promise<PackPreflight>;
  /** Starts the `pack` job (progress through `job-progress`). */
  addPack(req: AddPackRequest): Promise<JobStatus>;
  listPacks(): Promise<PackInfo[]>;
  /** `pack locate`: sample check by size and hash, then the new root. */
  locatePack(pack: string, dir: string): Promise<PackLocateResult>;
  detectGit(): Promise<GitInfo>;
  /** Make an empty or new folder a catalog (optionally `git init`), then open it. */
  initCatalog(dir: string, git: boolean): Promise<InitCatalogResult>;
}

/** Decode the binary `search` reply ("ASR1"). Shared by tauri.ts and bridge.ts. */
export function decodeRows(buf: ArrayBuffer): SearchRows {
  const dv = new DataView(buf);
  const magic = String.fromCharCode(dv.getUint8(0), dv.getUint8(1), dv.getUint8(2), dv.getUint8(3));
  if (magic !== "ASR1") throw { kind: "error", message: "unexpected search reply" };
  const count = dv.getUint32(4, true);
  const generation = Number(dv.getBigInt64(8, true));
  const rows = new Uint32Array(count);
  for (let i = 0; i < count; i++) rows[i] = dv.getUint32(16 + i * 4, true);
  return { generation, rows };
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Tauri inside the app; otherwise `VITE_BACKEND` (`bridge` | `mock`, default mock). */
export type BackendKind = Backend["kind"];
