// Real backend: Tauri IPC commands + events + custom URI protocols (`thumb`, `pack`).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { decodeRows, type Backend, type Unlisten } from "./backend";
import { normalizeError } from "./errors";
import type { AddPackRequest, GitInfo, InitCatalogResult, PackInfo, PackLocateResult, PackPreflight } from "./types";
import type { AddListingRequest, ApplyUpdateRequest, CliInfo, ListingPreflight, ListingPreflightRequest, StagedUpdate, StageUpdateRequest, UpdatePreflight } from "./types";
import type { PackLicenseReport, SetLicenseRequest, SetLicenseResult } from "./types";
import type { DetectOutcome, EditPackRequest, EditPackResult, RemovedPack, RemovePackReport, RemovePackRequest, RestorePackRequest, RestorePackResult } from "./types";
import type { AppEvent, AppState, AssetCard, AssetView, CardsResponse, ClipSource, FacetCounts, FolderListing, JobStatus, KitsResponse, PackFile, ProjectDto, RelatedResponse, SearchQuery, SearchRows, Settings, SyncResult, TagResult, TaxonomyResponse } from "./types";

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw normalizeError(e);
  }
}

function isWindows(): boolean {
  return typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
}

/** Custom protocol URL: `http://{scheme}.localhost/...` on Windows (WebView2), `{scheme}://localhost/...` elsewhere. */
export function protocolUrl(scheme: "thumb" | "pack", path: string, windows = isWindows()): string {
  return windows ? `http://${scheme}.localhost/${path}` : `${scheme}://localhost/${path}`;
}

/** Normalize what `invoke` hands back for a binary reply into an ArrayBuffer. */
export function toArrayBuffer(raw: unknown): ArrayBuffer {
  if (raw instanceof ArrayBuffer) return raw;
  if (ArrayBuffer.isView(raw)) {
    const v = raw as ArrayBufferView;
    return v.buffer.slice(v.byteOffset, v.byteOffset + v.byteLength) as ArrayBuffer;
  }
  if (Array.isArray(raw)) return Uint8Array.from(raw as number[]).buffer;
  throw normalizeError({ kind: "error", message: "unexpected search reply" });
}

/** `{id}/{size}?v={token}` for the `thumb` protocol and the bridge's `/thumb/`. The ID is encoded
 *  too (WP-66 D4): a hostile ID such as `../x?y` stays one path segment, which the backend refuses
 *  because real IDs are `[A-Za-z0-9_-]`. */
export function thumbPath(card: { id: string; thumbVersion: string }, size: number): string {
  return `${encodeURIComponent(card.id)}/${size}?v=${encodeURIComponent(card.thumbVersion)}`;
}

/** `{id}/{size}?f={frame}&v={token}`: an SWF frame on the `thumb` protocol and the bridge's
 *  `/thumb/` (contract v5 §19.26.5). The ID is encoded as in {@link thumbPath}. */
export function framePath(card: { id: string; thumbVersion: string }, size: number, frame: number): string {
  return `${encodeURIComponent(card.id)}/${size}?f=${frame}&v=${encodeURIComponent(card.thumbVersion)}`;
}

export function createTauriBackend(): Backend {
  return {
    kind: "tauri",

    getAppState: () => call<AppState>("get_app_state"),
    setCatalog: (dir) => call<AppState>("set_catalog", { dir }),
    pickCatalog: () => call<AppState | null>("pick_catalog"),
    updateSettings: (patch: Partial<Settings>) => call<Settings>("update_settings", { patch }),

    search: async (q: SearchQuery): Promise<SearchRows> => decodeRows(toArrayBuffer(await call<unknown>("search", { q }))),
    facetCounts: (q) => call<FacetCounts>("facet_counts", { q }),
    getCards: (generation, rows, query) => call<CardsResponse>("get_cards", { generation, rows, query: query && query.trim() ? query : null }),
    getAssetView: (id) => call<AssetView>("get_asset_view", { id }),
    listRelated: (id, mode, limit) => call<RelatedResponse>("list_related", { id, mode, limit: limit ?? null }),
    compatibleClips: (id) => call<ClipSource[]>("compatible_clips", { id }),
    listTaxonomy: () => call<TaxonomyResponse>("list_taxonomy"),
    listKits: (pack) => call<KitsResponse>("list_kits", { pack: pack ?? null }),
    listFolders: (pack, folder) => call<FolderListing>("list_folders", { pack, folder: folder ?? null }),
    setViewport: (visible, nearby) => call<void>("set_viewport", { visible, nearby }),

    thumbnailUrl: (card: Pick<AssetCard, "id" | "thumbVersion">, size: number) => protocolUrl("thumb", thumbPath(card, size)),
    frameUrl: (card: Pick<AssetCard, "id" | "thumbVersion">, size: number, frame: number) =>
      protocolUrl("thumb", framePath(card, size, frame)),
    packUrl: (file: PackFile) => protocolUrl("pack", file.packPath),

    copyPaths: (ids, format) => call<string>("copy_paths", { ids, format: format ?? null }),
    startDrag: (ids, format) => call<void>("start_drag", { ids, format: format ?? null }),
    reveal: (id, format) => call<void>("reveal", { id, format: format ?? null }),
    listProjects: () => call<ProjectDto[]>("list_projects"),
    importIntoProject: (project, items) => call<SyncResult>("import_into_project", { project, items }),
    tagAssets: (req) => call<TagResult>("tag_assets", { req }),
    startJob: (job) => call<JobStatus>("start_job", { job }),
    cancelJob: (job) => call<JobStatus>("cancel_job", { job }),

    pickFolder: (title) => call<string | null>("pick_folder", { title: title ?? null }),
    preflightPack: (dir) => call<PackPreflight>("preflight_pack", { dir }),
    addPack: (req: AddPackRequest) => call<JobStatus>("add_pack", { req }),
    listPacks: () => call<PackInfo[]>("list_packs"),
    locatePack: (pack, dir) => call<PackLocateResult>("locate_pack", { pack, dir }),
    detectGit: () => call<GitInfo>("detect_git"),
    initCatalog: (dir, git) => call<InitCatalogResult>("init_catalog", { dir, git }),

    pickFile: (title) => call<string | null>("pick_file", { title: title ?? null }),
    preflightUpdate: (pack, dir) => call<UpdatePreflight>("preflight_update", { pack, dir }),
    stageUpdate: (req: StageUpdateRequest) => call<JobStatus>("stage_update", { req }),
    getStagedUpdate: (pack) => call<StagedUpdate | null>("get_staged_update", { pack }),
    applyUpdate: (req: ApplyUpdateRequest) => call<JobStatus>("apply_update", { req }),
    discardUpdate: (pack, version) => call<boolean>("discard_update", { pack, version }),
    preflightListing: (req: ListingPreflightRequest) => call<ListingPreflight>("preflight_listing", { req }),
    addPackListing: (req: AddListingRequest) => call<JobStatus>("add_pack_listing", { req }),
    cliInfo: () => call<CliInfo>("cli_info"),

    // Licence and hidden formats (contract v5 §19.24.3, §19.25.6).
    getPackLicense: (pack) => call<PackLicenseReport>("get_pack_license", { pack }),
    setPackLicense: (req: SetLicenseRequest) => call<SetLicenseResult>("set_pack_license", { req }),
    setHiddenFormats: (formats) => call<string[]>("set_hidden_formats", { formats }),

    // Pack management and licence detection (contract v5 §19.27, WP-78).
    removePack: (req: RemovePackRequest) => call<RemovePackReport>("remove_pack", { req }),
    restorePack: (req: RestorePackRequest) => call<RestorePackResult>("restore_pack", { req }),
    editPack: (req: EditPackRequest) => call<EditPackResult>("edit_pack", { req }),
    listRemovedPacks: () => call<RemovedPack[]>("list_removed_packs"),
    detectLicenses: (apply, missingOnly) => call<DetectOutcome[]>("detect_licenses", { apply, missingOnly }),
    refreshPack: (pack) => call<JobStatus>("refresh_pack", { pack }),
    folderPath: (pack, folder) => call<string>("folder_path", { pack, folder }),
    revealFolder: (pack, folder) => call<void>("reveal_folder", { pack, folder }),

    async onEvent(cb: (e: AppEvent) => void): Promise<Unlisten> {
      const a = await listen<AppEvent>("catalog-changed", (e) => cb(e.payload));
      const b = await listen<AppEvent>("job-progress", (e) => cb(e.payload));
      return () => {
        a();
        b();
      };
    },
  };
}
