// Dev bridge backend (§19.5.9): the app's commands over HTTP on 127.0.0.1:1430
// (`POST /api/<name>`, `GET /api/events?after=N`, `GET /thumb/..`, `GET /pack/..`).
import { decodeRows, type Backend, type Unlisten } from "./backend";
import { BackendFault, normalizeError } from "./errors";
import { framePath, thumbPath } from "./tauri";
import type { AddPackRequest, GitInfo, InitCatalogResult, PackInfo, PackLocateResult, PackPreflight } from "./types";
import type { AddListingRequest, ApplyUpdateRequest, CliInfo, ListingPreflight, ListingPreflightRequest, StagedUpdate, StageUpdateRequest, UpdatePreflight } from "./types";
import type { PackLicenseReport, SetLicenseRequest, SetLicenseResult } from "./types";
import type { DetectOutcome, EditPackRequest, EditPackResult, RemovedPack, RemovePackReport, RemovePackRequest, RestorePackRequest, RestorePackResult } from "./types";
import type { AppEvent, AppState, AssetView, CardsResponse, ClipSource, FacetCounts, FolderListing, JobStatus, KitsResponse, ProjectDto, SearchRows, Settings, SyncResult, TagResult, TaxonomyResponse } from "./types";

/** The bridge URL on the page's own loopback name. `localhost` and `127.0.0.1` are different
 *  sites, and the bridge refuses a cross-site request that carries no Origin, such as the grid's
 *  <img> thumbnails (WP-65 L4); the bridge accepts both names in `Host`. */
export function bridgeBase(configured: string, pageHost: string | undefined): string {
  try {
    const u = new URL(configured);
    const loopback = (h: string) => h === "localhost" || h === "127.0.0.1";
    if (pageHost && loopback(pageHost) && loopback(u.hostname)) u.hostname = pageHost;
    return u.href.replace(/\/$/, "");
  } catch {
    return configured;
  }
}

const BASE = bridgeBase((import.meta.env.VITE_BRIDGE_URL as string | undefined) ?? "http://127.0.0.1:1430", typeof location === "undefined" ? undefined : location.hostname);

async function failure(res: Response): Promise<BackendFault> {
  try {
    return normalizeError(await res.json());
  } catch {
    return new BackendFault(res.status === 503 ? "unavailable" : "error", `bridge answered ${res.status}`);
  }
}

async function post(cmd: string, args: Record<string, unknown> = {}): Promise<Response> {
  let res: Response;
  try {
    res = await fetch(`${BASE}/api/${cmd}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(args) });
  } catch {
    throw new BackendFault("unavailable", `Can't reach the bridge at ${BASE}. Run \`just bridge\` first.`);
  }
  if (!res.ok) throw await failure(res);
  return res;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const res = await post(cmd, args);
  const text = await res.text();
  return (text ? JSON.parse(text) : null) as T;
}

export function createBridgeBackend(): Backend {
  return {
    kind: "bridge",

    getAppState: () => call<AppState>("get_app_state"),
    setCatalog: (dir) => call<AppState>("set_catalog", { dir }),
    pickCatalog: async () => {
      throw new BackendFault("unsupported", "The folder picker is only available in the desktop app. Type the catalog path instead.");
    },
    updateSettings: (patch: Partial<Settings>) => call<Settings>("update_settings", { patch }),

    search: async (q): Promise<SearchRows> => decodeRows(await (await post("search", { q })).arrayBuffer()),
    facetCounts: (q) => call<FacetCounts>("facet_counts", { q }),
    getCards: (generation, rows, query) => call<CardsResponse>("get_cards", { generation, rows, query: query && query.trim() ? query : null }),
    getAssetView: (id) => call<AssetView>("get_asset_view", { id }),
    listRelated: (id, mode, limit) => call("list_related", { id, mode, limit: limit ?? null }),
    compatibleClips: (id) => call<ClipSource[]>("compatible_clips", { id }),
    listTaxonomy: () => call<TaxonomyResponse>("list_taxonomy"),
    listKits: (pack) => call<KitsResponse>("list_kits", { pack: pack ?? null }),
    listFolders: (pack, folder) => call<FolderListing>("list_folders", { pack, folder: folder ?? null }),
    setViewport: (visible, nearby) => call<void>("set_viewport", { visible, nearby }),

    thumbnailUrl: (card, size) => `${BASE}/thumb/${thumbPath(card, size)}`,
    frameUrl: (card, size, frame) => `${BASE}/thumb/${framePath(card, size, frame)}`,
    packUrl: (file) => `${BASE}/pack/${file.packPath}`,

    copyPaths: async (ids, format) => (await (await post("copy_paths", { ids, format: format ?? null })).json()) as string,
    startDrag: async () => {
      throw new BackendFault("unsupported", "Drag-out is only available in the desktop app.");
    },
    reveal: async () => {
      throw new BackendFault("unsupported", "Show in Explorer is only available in the desktop app.");
    },
    listProjects: () => call<ProjectDto[]>("list_projects"),
    importIntoProject: (project, items) => call<SyncResult>("import_into_project", { project, items }),
    tagAssets: (req) => call<TagResult>("tag_assets", { req }),
    startJob: (job) => call<JobStatus>("start_job", { job }),
    cancelJob: (job) => call<JobStatus>("cancel_job", { job }),

    pickFolder: async () => {
      throw new BackendFault("unsupported", "The folder picker is only available in the desktop app. Type the folder path instead.");
    },
    preflightPack: (dir) => call<PackPreflight>("preflight_pack", { dir }),
    addPack: (req: AddPackRequest) => call<JobStatus>("add_pack", { req }),
    listPacks: () => call<PackInfo[]>("list_packs"),
    locatePack: (pack, dir) => call<PackLocateResult>("locate_pack", { pack, dir }),
    detectGit: () => call<GitInfo>("detect_git"),
    initCatalog: (dir, git) => call<InitCatalogResult>("init_catalog", { dir, git }),

    pickFile: async () => {
      throw new BackendFault("unsupported", "The file picker is only available in the desktop app. Type the file path instead.");
    },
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
    revealFolder: async () => {
      throw new BackendFault("unsupported", "Showing a folder needs the desktop app window");
    },

    async onEvent(cb: (e: AppEvent) => void): Promise<Unlisten> {
      let stop = false;
      let after = 0;
      (async () => {
        while (!stop) {
          try {
            const res = await fetch(`${BASE}/api/events?after=${after}`);
            if (!res.ok) throw new Error(String(res.status));
            const body = (await res.json()) as { next: number; events: AppEvent[] };
            after = body.next;
            for (const e of body.events) cb(e);
          } catch {
            await new Promise((r) => setTimeout(r, 2000));
          }
        }
      })();
      return () => {
        stop = true;
      };
    },
  };
}
