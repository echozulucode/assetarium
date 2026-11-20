// In-browser mock backend: deterministic generic catalog, no Rust needed. Used by `npm run dev:mock`,
// the screenshot and scroll-perf scripts and every UI test that wants a whole backend.
//
// URL switches (read once at start):
//   ?mock=empty   start without a catalog (setup screen); `set_catalog` with any folder then loads it
//   ?mock=250k    250,000 assets (scroll and search performance)
//   ?mock=1k      1,000 assets;   ?mock=<N>   N assets   (default 3,000)
//   ?cli=missing  Settings > Command line & MCP shows "not built" (WP-69)
// A dev hook `window.__assetariumMock.bump()` moves the catalog generation like a real re-index.
import { decodeRows, type Backend, type Unlisten } from "./backend";
import { BackendFault } from "./errors";
import { generateCatalog, KIND_PARENTS, type MockAsset, type MockCatalog } from "./mocklib/generate";
import { buildIndex, countFacets, matchAsset, parseQuery, searchMock, type SearchIndex } from "./mocklib/search";
import { mockListingLicense, mockPackDetect } from "./mocklib/license";
import { mockPreflight } from "./mocklib/packs";
import { mockRigMatch, mockRigOf, mockRigSummary, RIG_FULL, RIG_MEDIUM, rigWhy } from "./mocklib/rig";
import { compareVersions, mockListingPreflight, mockStaged, mockUpdatePreflight } from "./mocklib/update";
import { thumbDataUri, thumbVersionFor } from "./mocklib/thumbs";
import type {
  AddListingRequest,
  ApplyUpdateRequest,
  CliInfo,
  StagedUpdate,
  StageUpdateRequest,
  AddPackRequest,
  AppEvent,
  AppState,
  AssetAnalysis,
  AssetCard,
  AssetDetail,
  AssetView,
  CardsResponse,
  ClipSource,
  FacetCounts,
  FolderListing,
  JobStatus,
  PackDto,
  PackFile,
  PackInfo,
  LicenseInfo,
  PackLicenseReport,
  ProjectDto,
  RelatedAsset,
  RelatedResponse,
  SearchQuery,
  SearchRows,
  SetLicenseRequest,
  SetLicenseResult,
  Settings,
  SheetGrid,
  SyncResult,
  TagResult,
  ViewerSource,
} from "./types";

const DEFAULT_SETTINGS: Settings = { cellSize: 160, autoAnalyze: true, background: "checker", preferredFormat: "glb", viewerGrid: true };
const MOCK_ROOT = "C:\\mock\\packs";

export interface MockOptions {
  /** `empty` starts in setup mode. */
  mode?: "empty" | "default";
  count?: number;
  /** Artificial latency per call (ms), for loading-state screenshots. */
  latencyMs?: number;
  /** `cli_info` reports the CLI as not built (WP-69). */
  cliMissing?: boolean;
}

function optionsFromUrl(): MockOptions {
  if (typeof location === "undefined") return {};
  const p = new URLSearchParams(location.search);
  const latencyMs = p.get("latency") ? Number(p.get("latency")) : 0;
  if (p.get("cli") === "missing") return { ...optionsFromUrlBase(p, latencyMs), cliMissing: true };
  return optionsFromUrlBase(p, latencyMs);
}

function optionsFromUrlBase(p: URLSearchParams, latencyMs: number): MockOptions {
  const m = p.get("mock");
  if (m === "empty") return { mode: "empty", latencyMs };
  if (m === "250k") return { count: 250_000, latencyMs };
  if (m === "1k") return { count: 1000, latencyMs };
  if (m && /^\d+$/.test(m)) return { count: Number(m), latencyMs };
  return { latencyMs };
}

const hex = (n: number) => (n >>> 0).toString(16).padStart(8, "0");
const encodePath = (p: string) => p.split("/").map(encodeURIComponent).join("/");

export function createMockBackend(options: MockOptions = optionsFromUrl()): Backend & { __bump(): void } {
  const count = options.count ?? 3000;
  const latency = options.latencyMs ?? 0;
  let cache: { key: string; rows: Uint32Array } | null = null;
  let cat: MockCatalog | null = null;
  let ix: SearchIndex | null = null;
  let generation = 1;
  let settings: Settings = { ...DEFAULT_SETTINGS };
  /** Machine-local hidden formats (contract v5 §19.25.6). The mock lists them; it does not filter yet. */
  let hiddenFormats: string[] = ["url", "xml"];
  const jobs: JobStatus[] = [
    { job: "analyze", state: "idle", done: 0, total: 0, pack: null, message: null },
    { job: "thumbs", state: "idle", done: 0, total: 0, pack: null, message: null },
  ];
  const listeners = new Set<(e: AppEvent) => void>();
  const emit = (e: AppEvent) => listeners.forEach((l) => l(e));
  const timers = new Map<string, ReturnType<typeof setInterval>>();
  const packFiles = new Map<string, string>(); // packPath -> thumbVersion

  // Catalog management (WP-68): packs added in this session, roots, and one moved pack folder
  // (root missing until "located") so the Packs view shows both states.
  let catalogPath = "C:\\mock\\catalog";
  let added: PackDto[] = [];
  const roots = new Map<string, string>();
  const missing = new Set<string>();
  // Pack update (WP-69): committed releases after an update, staged updates waiting for review.
  const releases = new Map<string, string>();
  const staged = new Map<string, StagedUpdate>();
  // Licences (WP-71U): set or changed in this session (null = cleared), with the recorded file.
  const licenses = new Map<string, LicenseInfo | null>();
  const load = () => {
    cat = generateCatalog(count);
    ix = buildIndex(cat.assets, cat.packs);
    cache = null;
    roots.clear();
    missing.clear();
    releases.clear();
    staged.clear();
    licenses.clear();
    added = [];
    for (const p of cat.packs) roots.set(p.pack, `${MOCK_ROOT}\\${p.pack}`);
    const last = cat.packs[cat.packs.length - 1];
    if (cat.packs.length > 1 && last) {
      roots.set(last.pack, `D:\\old-drive\\packs\\${last.pack}`);
      missing.add(last.pack);
    }
  };
  const loadEmpty = () => {
    cat = { assets: [], packs: [], rowOf: () => undefined };
    ix = buildIndex([], []);
    cache = null;
    roots.clear();
    missing.clear();
    added = [];
  };
  const packList = (): PackDto[] =>
    [...(cat?.packs ?? []).map(({ kinds: _k, subpacks: _s, theme: _t, ...p }) => ({ ...p, available: !missing.has(p.pack) && roots.has(p.pack) })), ...added].map((p) => {
      const l = licenses.get(p.pack);
      const lic = l === undefined ? {} : { license: l?.id, commitToRepo: l ? l.commitToRepo === "allowed" : p.commitToRepo };
      return { ...p, ...lic, release: releases.get(p.pack) ?? p.release, available: roots.has(p.pack) && !missing.has(p.pack) };
    });
  if (options.mode !== "empty") load();

  const pause = async () => {
    if (latency > 0) await new Promise((r) => setTimeout(r, latency));
    else await Promise.resolve();
  };
  const need = (): { cat: MockCatalog; ix: SearchIndex } => {
    if (!cat || !ix) throw new BackendFault("no_catalog", "No catalog is open yet.");
    return { cat, ix };
  };
  const ranked = (q: SearchQuery): Uint32Array => {
    const { ix } = need();
    const key = JSON.stringify([generation, q.query, q.filters]);
    if (cache?.key === key) return cache.rows;
    const rows = searchMock(ix, q.query, q.filters);
    cache = { key, rows };
    return rows;
  };

  const appState = (): AppState => ({
    version: "0.1.0-mock",
    platform: "mock",
    catalog: cat
      ? { path: catalogPath, generation, packs: packList(), assets: cat.assets.length + added.reduce((n, p) => n + p.assets, 0), warnings: [] }
      : null,
    setupNeeded: !cat,
    setupProblem: cat ? null : "No catalog is configured yet.",
    settings,
    jobs: jobs.map((j) => ({ ...j })),
    hiddenFormats: [...hiddenFormats],
  });

  const cardOf = (a: MockAsset, query?: string): AssetCard => {
    let matchField: string | null = null;
    if (query && query.trim() && ix) {
      const m = matchAsset(ix, a.row, parseQuery(query));
      if (m?.field && m.field !== "name") matchField = m.field;
    }
    return {
      row: a.row,
      id: a.id,
      handle: a.handle,
      name: a.name,
      kind: a.kind,
      media: a.media,
      pack: a.pack,
      subpack: a.subpack,
      category: a.category,
      tags: a.tags.slice(0, 6),
      formats: a.formats,
      status: a.active ? "active" : "tombstoned",
      rigged: a.rigged,
      animated: a.animated,
      thumbVersion: thumbVersionFor(a),
      matchField,
    };
  };

  const byId = (id: string): MockAsset => {
    const { cat } = need();
    const row = cat.rowOf(id);
    if (row === undefined) throw new BackendFault("not_found", `No asset ${id}.`);
    return cat.assets[row];
  };

  const packFile = (a: MockAsset, rel: string): PackFile => {
    const packPath = `${encodeURIComponent(a.pack)}/${encodePath(rel)}`;
    packFiles.set(packPath, thumbVersionFor(a));
    return { rel, packPath, size: 20_000 + ((a.row * 7919 + rel.length * 131) % 900_000) };
  };

  const gridFor = (a: MockAsset): SheetGrid => {
    const t = a.tile ?? 16;
    return { tileW: t, tileH: t, cols: 16, rows: 12, margin: 0, spacing: 0, confidence: 0.95, method: "name", frames: [] };
  };

  const viewerFor = (a: MockAsset): ViewerSource => {
    const fmt = a.formats.includes(settings.preferredFormat) ? settings.preferredFormat : a.formats[0];
    const main = packFile(a, a.paths[a.formats.indexOf(fmt)]);
    const dir = a.paths[0].slice(0, a.paths[0].lastIndexOf("/"));
    const base: ViewerSource = { kind: "none", format: fmt, main, files: [main], rig: null, clips: [], width: null, height: null, grid: null, durationMs: null, problem: null };
    if (a.media === "model") {
      const files = fmt === "gltf" ? [main, packFile(a, `${dir}/${a.name}.bin`), packFile(a, `textures/${a.pack}_atlas.png`)] : [main];
      return { ...base, kind: "model", files, rig: mockRigOf(a)?.signature ?? null, clips: a.animated ? ["idle", "walk", "run", "attack", "hit", "death"] : [] };
    }
    if (a.media === "image") {
      const sheet = a.kind === "sheet";
      return { ...base, kind: sheet ? "sheet" : "image", width: sheet ? 256 : 64, height: sheet ? 192 : 64, grid: sheet ? gridFor(a) : null };
    }
    return { ...base, kind: "audio", durationMs: 600 + ((a.row * 977) % 42_000) };
  };

  const detailFor = (a: MockAsset): AssetDetail => {
    const dir = a.paths[0].slice(0, a.paths[0].lastIndexOf("/"));
    const companions: AssetDetail["companions"] = {};
    if (a.media === "model") {
      for (const f of a.formats) {
        companions[f] = [{ path: `textures/${a.pack}_atlas.png`, via: "material" }];
        if (f === "gltf") companions[f].push({ path: `${dir}/${a.name}.bin`, via: "uri" });
        if (f === "obj") companions[f].push({ path: `${dir}/${a.name}.mtl`, via: "mtllib" });
      }
    }
    const sources = ["fact", "publisher", "rules", "folder"] as const;
    const tags = a.tags.map((tag, i) => ({ tag, source: sources[i % sources.length], confidence: i < 2 ? undefined : 0.9, provisional: false }));
    if (a.row % 5 === 0) tags.push({ tag: "decor", source: "llm" as never, confidence: 0.72, provisional: true });
    return {
      id: a.id,
      handle: a.handle,
      name: a.name,
      kind: a.kind,
      media: a.media,
      category: a.category,
      pack: a.pack,
      subpack: a.subpack ?? undefined,
      license: licenses.has(a.pack) ? licenses.get(a.pack)?.id : need().ix.packs.get(a.pack)?.license,
      status: a.active ? "active" : "tombstoned",
      firstSeen: "2026-11-02T09:14:00Z",
      lastSeen: "2026-11-17T08:00:00Z",
      reps: a.formats.map((format, i) => ({ format, path: a.paths[i], size: packFile(a, a.paths[i]).size, hash: "b3:" + hex(a.row * 2654435761 + i) + hex(a.row + 99) })),
      companions,
      tags,
      facets: Object.fromEntries(a.facets.map(([n, v]) => [n, [v]])),
      kits: a.subpack ? [{ kit: `${a.pack}-${a.subpack}`, role: "member" }] : [],
    };
  };

  const analysisFor = (a: MockAsset, d: AssetDetail): AssetAnalysis => ({
    truncated: false,
    reps: d.reps.map((r) => ({
      format: r.format,
      path: r.path,
      analyzer: a.media === "model" ? "gltf" : a.media === "image" ? "png" : "audio",
      status: "ok" as const,
      facts:
        a.media === "model"
          ? { triangles: 400 + ((a.row * 37) % 9000), vertices: 300 + ((a.row * 29) % 6000), materials: 1 + (a.row % 3), animations: a.animated ? 6 : 0, bounds: [1 + (a.row % 3), 1 + (a.row % 2), 1] }
          : a.media === "image"
            ? { width: a.kind === "sheet" ? 256 : 64, height: a.kind === "sheet" ? 192 : 64, alpha: true }
            : { durationMs: 600 + ((a.row * 977) % 42_000), sampleRate: 44100, channels: 1 + (a.row % 2) },
    })),
  });

  const relatedOf = (a: MockAsset, mode: RelatedResponse["mode"], limit: number): RelatedAsset[] => {
    const { cat } = need();
    if (mode === "rig") return rigRelated(a, cat.assets, limit);
    const out: RelatedAsset[] = [];
    const base = a.name.split("_")[0];
    for (let d = 1; d < 4000 && out.length < limit; d++) {
      for (const r of [a.row - d, a.row + d]) {
        const b = cat.assets[r];
        if (!b || b.pack !== a.pack || out.length >= limit) continue;
        const ok =
          mode === "family" ? b.name.split("_")[0] === base : mode === "kit" ? b.subpack === a.subpack && b.category === a.category : mode === "subpack" ? b.subpack === a.subpack : b.rigged && a.rigged;
        if (ok) out.push({ id: b.id, handle: b.handle, name: b.name, kind: b.kind, pack: b.pack, formats: b.formats });
      }
    }
    return out;
  };

  /** Mode rig (§19.24.2): exact, then compatible; animations first, then name, then ID. */
  const rigRelated = (a: MockAsset, assets: MockAsset[], limit: number): RelatedAsset[] => {
    if (!mockRigOf(a)) return [];
    const match = new Map([RIG_FULL, RIG_MEDIUM].map((r) => [r.signature, mockRigMatch(a, r, assets)]));
    const out: (RelatedAsset & { rig: NonNullable<RelatedAsset["rig"]> })[] = [];
    for (const b of assets) {
      const sig = b !== a && b.active ? mockRigOf(b)?.signature : undefined;
      const m = sig ? match.get(sig) : null;
      if (!m) continue;
      out.push({ id: b.id, handle: b.handle, name: b.name, kind: b.kind, pack: b.pack, formats: b.formats, rig: m, why: rigWhy(m) });
    }
    const rank = (r: (typeof out)[number]) => (r.rig.relation === "exact" ? 0 : 2) + (r.kind === "animation" ? 0 : 1);
    out.sort((x, y) => rank(x) - rank(y) || (x.name < y.name ? -1 : x.name > y.name ? 1 : x.id < y.id ? -1 : 1));
    return out.slice(0, limit);
  };

  const folderListing = (pack: string, folder?: string): FolderListing => {
    const { cat } = need();
    const f = (folder ?? "").replace(/\/+$/, "");
    const subs = new Map<string, Set<string>>();
    const assets: Record<string, unknown>[] = [];
    for (const a of cat.assets) {
      if (a.pack !== pack || !a.active) continue;
      const p = a.paths[0];
      if (f && !p.startsWith(f + "/")) continue;
      const rest = f ? p.slice(f.length + 1) : p;
      const slash = rest.indexOf("/");
      if (slash < 0) {
        if (assets.length < 50)
          assets.push({ id: a.id, handle: a.handle, name: a.name, kind: a.kind, media: a.media, category: a.category, formats: a.formats, paths: a.formats.map((format, i) => ({ format, path: a.paths[i] })) });
      } else {
        const name = rest.slice(0, slash);
        let s = subs.get(name);
        if (!s) subs.set(name, (s = new Set()));
        s.add(a.id);
      }
    }
    const subfolders = [...subs].map(([name, ids]) => ({ name, path: f ? `${f}/${name}` : name, assets: ids.size })).sort((x, y) => (x.name < y.name ? -1 : 1));
    return { pack, folder: f, parent: f ? f.split("/").slice(0, -1).join("/") : undefined, subfolders, subfoldersTotal: subfolders.length, assets, assetsTotal: assets.length };
  };

  const setJob = (job: JobStatus["job"], patch: Partial<JobStatus>): JobStatus => {
    let j = jobs.find((x) => x.job === job);
    if (!j) jobs.push((j = { job, state: "idle", done: 0, total: 0, pack: null, message: null }));
    Object.assign(j, patch);
    emit({ type: "job-progress", ...j });
    return { ...j };
  };

  /** Run `steps` as job `job` on a 250 ms timer (WP-69): each step's progress, `onStep` after
   *  a step (return a string to fail the job with it), then `finish()` for the done message. */
  const runSteps = (job: "pack" | "update", pack: string, steps: { stage: string; ticks: number; total: number }[], onStep: (stage: string) => string | void, finish: () => string): JobStatus => {
    let step = 0;
    let tick = 0;
    timers.get(job) && clearInterval(timers.get(job));
    const first = setJob(job, { state: "running", done: 0, total: 0, pack, message: steps[0]?.stage ?? null });
    timers.set(
      job,
      setInterval(() => {
        const st = steps[step];
        tick++;
        const done = st.total ? Math.min(st.total, Math.round((st.total * tick) / st.ticks)) : 0;
        setJob(job, { message: st.stage, done, total: st.total });
        if (tick < st.ticks) return;
        const failed = onStep(st.stage);
        if (failed) {
          clearInterval(timers.get(job));
          timers.delete(job);
          setJob(job, { state: "failed", done: 0, total: 0, message: failed });
          return;
        }
        step++;
        tick = 0;
        if (step >= steps.length) {
          clearInterval(timers.get(job));
          timers.delete(job);
          setJob(job, { state: "done", done: 0, total: 0, message: finish() });
        }
      }, 250),
    );
    return first;
  };
  const catalogJobIdle = () => {
    if (jobs.find((j) => j.job === "pack")?.state === "running") throw new BackendFault("unavailable", "a pack is being added; wait for it or cancel it first");
    if (jobs.find((j) => j.job === "update")?.state === "running") throw new BackendFault("unavailable", "a pack update is running; wait for it or cancel it first");
  };
  const packOf = (pack: string): PackDto => {
    const p = packList().find((x) => x.pack === pack);
    if (!p) throw new BackendFault("not_found", `pack ${pack} has no committed release in this catalog`);
    return p;
  };
  const isAbs = (d: string) => /^([A-Za-z]:[\\/]|\\\\|\/)/.test(d.trim());
  const licenseInfoOf = (p: PackDto): LicenseInfo | undefined => {
    const l = licenses.get(p.pack);
    if (l !== undefined) return l ?? undefined;
    return p.license ? { id: p.license, commitToRepo: p.commitToRepo ? "allowed" : "forbidden" } : undefined;
  };

  const backend: Backend & { __bump(): void } = {
    kind: "mock",
    __bump() {
      generation++;
      cache = null;
      emit({ type: "catalog-changed", generation });
    },

    async getAppState() {
      await pause();
      return appState();
    },
    async setCatalog(dir) {
      await pause();
      const d = dir.trim();
      if (!d) throw new BackendFault("invalid", "Enter the path of the catalog folder.");
      if (/game-assets/i.test(d)) throw new BackendFault("invalid", "That folder is inside a pack root; the catalog must live outside the asset folders.");
      load();
      generation++;
      return appState();
    },
    async pickCatalog() {
      throw new BackendFault("unsupported", "The folder picker is only available in the desktop app.");
    },
    async updateSettings(patch) {
      await pause();
      settings = { ...settings, ...patch };
      return settings;
    },

    async search(q): Promise<SearchRows> {
      await pause();
      const rows = ranked(q);
      return decodeRows(encodeRowsBuffer(generation, rows));
    },
    async facetCounts(q): Promise<FacetCounts> {
      await pause();
      const rows = ranked(q);
      const selected = q.filters.formats ?? [];
      return { generation, total: rows.length, groups: countFacets(need().ix, rows), hiddenFormats: hiddenFormats.filter((f) => !selected.includes(f)), hiddenExcluded: 0 };
    },
    async getCards(gen, rows, query): Promise<CardsResponse> {
      await pause();
      const { cat } = need();
      if (gen !== generation) throw new BackendFault("stale", "The catalog changed; search again.");
      return { generation, cards: rows.filter((r) => r < cat.assets.length).map((r) => cardOf(cat.assets[r], query)) };
    },
    async getAssetView(id): Promise<AssetView> {
      await pause();
      const a = byId(id);
      const detail = detailFor(a);
      const analysis = analysisFor(a, detail);
      const rig = mockRigSummary(a, need().cat.assets);
      return { detail: { ...detail, analysis, ...(rig ? { rig } : {}) }, analysis, viewer: viewerFor(a), formats: a.formats, available: true };
    },
    async listRelated(id, mode, limit = 24): Promise<RelatedResponse> {
      await pause();
      return { id, mode, related: relatedOf(byId(id), mode, limit) };
    },
    async compatibleClips(id): Promise<ClipSource[]> {
      await pause();
      const a = byId(id);
      if (!a.rigged) return [];
      // Two clip files per relation (exact first), like compatible_clips with both relations.
      const rel = relatedOf(a, "rig", 400).filter((r) => r.kind === "animation");
      const pick = [...rel.filter((r) => r.rig?.relation === "exact").slice(0, 2), ...rel.filter((r) => r.rig?.relation === "compatible").slice(0, 2)];
      return pick.map((r) => {
        const b = byId(r.id);
        const v = viewerFor(b);
        return { assetId: b.id, name: b.name, format: v.format ?? "glb", main: v.main!, files: v.files, clips: ["idle", "walk", "run", "wave"], relation: r.rig!.relation, missingOnModel: r.rig!.missingHere };
      });
    },
    async listTaxonomy() {
      await pause();
      const { cat } = need();
      return { version: "1", kinds: [...new Set(cat.assets.map((a) => a.kind))].map((k) => ({ name: k, parent: KIND_PARENTS[k] ?? null })), categories: [...new Set(cat.assets.map((a) => a.category))] };
    },
    async listKits(pack) {
      await pause();
      const { cat } = need();
      return { kits: cat.packs.filter((p) => !pack || p.pack === pack).flatMap((p) => p.subpacks.map((s) => ({ kit: `${p.pack}-${s}`, pack: p.pack, title: s, members: 40 }))) };
    },
    async listFolders(pack, folder) {
      await pause();
      return folderListing(pack, folder);
    },
    async setViewport() {},

    thumbnailUrl: (card) => thumbDataUri(card.thumbVersion),
    packUrl: (file) => (packFiles.has(file.packPath) && /\.png$/i.test(file.rel) ? thumbDataUri(packFiles.get(file.packPath)!) : "data:application/octet-stream;base64,"),

    async copyPaths(ids, format) {
      await pause();
      return ids
        .flatMap((id) => {
          const a = byId(id);
          const i = Math.max(0, format ? a.formats.indexOf(format) : 0);
          return [`${MOCK_ROOT}\\${a.pack}\\${a.paths[i].replace(/\//g, "\\")}`];
        })
        .join("\n");
    },
    async startDrag() {
      throw new BackendFault("unsupported", "Drag-out is only available in the desktop app.");
    },
    async reveal() {
      throw new BackendFault("unsupported", "Show in Explorer is only available in the desktop app.");
    },
    async listProjects(): Promise<ProjectDto[]> {
      await pause();
      return [
        { path: "C:\\Projects\\sample-godot-game", exists: true, engine: "godot4" },
        { path: "C:\\Projects\\prototype-two", exists: true, engine: "godot4" },
      ];
    },
    async importIntoProject(_project, items): Promise<SyncResult> {
      await pause();
      const written = items.map((it) => {
        const a = byId(it.id);
        const fmt = it.format ?? a.formats[0];
        return { dest: it.dest ?? `assets/${a.pack}/${a.name}.${fmt}`, hash: "b3:" + hex(a.row * 31) + hex(a.row) };
      });
      return { written, removed: [], kept: [], skipped: [], lockUpdated: true };
    },
    async tagAssets(req): Promise<TagResult> {
      await pause();
      const updated = req.ids.map((id) => {
        const a = byId(id);
        for (const t of req.add ?? []) if (!a.tags.includes(t)) a.tags = [...a.tags, t];
        if (req.remove?.length) a.tags = a.tags.filter((t) => !req.remove!.includes(t));
        if (req.category) a.category = req.category;
        return { id, tags: a.tags.slice(), category: a.category };
      });
      ix = buildIndex(need().cat.assets, need().cat.packs);
      backend.__bump();
      const files = [...new Set(req.ids.map((id) => `packs/${byId(id).pack}/tags.yaml`))].sort();
      return { updated, files, notFound: [] };
    },
    async startJob(job) {
      await pause();
      const total = job === "analyze" ? 120 : 400;
      timers.get(job) && clearInterval(timers.get(job));
      let done = 0;
      const first = setJob(job, { state: "running", done: 0, total, pack: cat?.packs[0]?.pack ?? null, message: null });
      timers.set(
        job,
        setInterval(() => {
          done = Math.min(total, done + Math.ceil(total / 24));
          if (done >= total) {
            clearInterval(timers.get(job));
            timers.delete(job);
            setJob(job, { state: "done", done, total, message: null });
          } else setJob(job, { done });
        }, 250),
      );
      return first;
    },
    async cancelJob(job) {
      await pause();
      const t = timers.get(job);
      if (t) clearInterval(t);
      timers.delete(job);
      const j = jobs.find((x) => x.job === job);
      if (job === "pack" && j?.state === "running") return setJob(job, { state: "canceled", message: `canceled; adding ${j.pack} again resumes where it stopped` });
      if (job === "update" && j?.state === "running") return setJob(job, { state: "canceled", message: `canceled; staging ${j.pack} again resumes where it stopped` });
      return setJob(job, { state: "canceled" });
    },

    async pickFolder() {
      throw new BackendFault("unsupported", "The folder picker is only available in the desktop app. Type the folder path instead.");
    },
    async preflightPack(dir) {
      await pause();
      if (!cat) throw new BackendFault("no_catalog", "No catalog is open yet.");
      if (!/^([A-Za-z]:[\\/]|\\\\|\/)/.test(dir.trim())) throw new BackendFault("invalid", "The pack folder must be an absolute path.");
      return mockPreflight(dir, { catalog: catalogPath, roots, taken: packList().map((p) => p.pack) });
    },
    async addPack(req: AddPackRequest) {
      await pause();
      if (!cat) throw new BackendFault("no_catalog", "No catalog is open yet.");
      catalogJobIdle();
      const pf = mockPreflight(req.dir, { catalog: catalogPath, roots, taken: [] });
      const blocking = pf.notes.find((n) => n.blocking);
      if (blocking) throw new BackendFault("denied", blocking.message);
      if (packList().some((p) => p.pack === req.pack)) throw new BackendFault("denied", `pack ${req.pack} is already in this catalog; choose another pack ID (or use Update pack for a new release)`);
      const files = Math.min(pf.files, 4000);
      const steps: { stage: string; ticks: number; total: number }[] = [
        { stage: "walk", ticks: 3, total: 0 },
        { stage: "hash", ticks: 10, total: files },
        ...(req.chain ? [{ stage: "analyze", ticks: 5, total: Math.round(files * 0.6) }, { stage: "thumbs", ticks: 5, total: Math.round(files * 0.6) }, { stage: "classify", ticks: 2, total: 0 }] : []),
      ];
      const assets = Math.round(files * 0.6);
      let step = 0;
      let tick = 0;
      timers.get("pack") && clearInterval(timers.get("pack"));
      const first = setJob("pack", { state: "running", done: 0, total: 0, pack: req.pack, message: "walk" });
      timers.set(
        "pack",
        setInterval(() => {
          const st = steps[step];
          tick++;
          const done = st.total ? Math.min(st.total, Math.round((st.total * tick) / st.ticks)) : st.stage === "walk" ? Math.round((files * tick) / st.ticks) : 0;
          setJob("pack", { message: st.stage, done, total: st.total });
          if (tick < st.ticks) return;
          if (st.stage === "hash") {
            // Committed: the pack is in the catalog now (one refresh), before the slower steps.
            const wasEmpty = (cat?.assets.length ?? 0) === 0 && added.length === 0;
            if (wasEmpty) load();
            added.push({ pack: req.pack, title: req.title || req.pack, license: req.license || undefined, commitToRepo: false, release: req.version, assets, available: true });
            if (req.license) licenses.set(req.pack, { id: req.license, ...(req.licenseFile ? { file: req.licenseFile } : {}), commitToRepo: "forbidden" });
            roots.set(req.pack, req.dir);
            backend.__bump();
          }
          step++;
          tick = 0;
          if (step >= steps.length) {
            clearInterval(timers.get("pack"));
            timers.delete("pack");
            const tail = req.chain ? `; ${assets} analyzed; ${assets} thumbnails; ${Math.round(assets * 0.8)} classified` : "";
            setJob("pack", { state: "done", done: 0, total: 0, message: `added ${req.pack} ${req.version}: ${files} files, ${assets} assets${tail}` });
            backend.__bump();
          }
        }, 250),
      );
      return first;
    },
    async listPacks(): Promise<PackInfo[]> {
      await pause();
      need();
      return packList().map((p) => ({
        pack: p.pack,
        title: p.title,
        release: p.release,
        assets: p.assets,
        license: p.license ?? null,
        root: roots.get(p.pack) ?? null,
        rootStatus: !roots.has(p.pack) ? "unset" : missing.has(p.pack) ? "missing" : "available",
        staged: staged.get(p.pack)?.to ?? null,
      }));
    },
    async locatePack(pack, dir) {
      await pause();
      need();
      if (!packList().some((p) => p.pack === pack)) throw new BackendFault("not_found", `pack ${pack} has no committed release in the catalog`);
      if (!dir.trim()) throw new BackendFault("invalid", "choose the pack folder");
      if (/wrong|other/i.test(dir)) throw new BackendFault("denied", `9 of 64 sampled file(s) do not match pack ${pack} release 1.0.0: Models/crate.glb: missing; ...`);
      roots.set(pack, dir.trim());
      missing.delete(pack);
      backend.__bump();
      return { pack, root: dir.trim(), verified: 64 };
    },
    async detectGit() {
      await pause();
      return { found: true, path: "C:\\Program Files\\Git\\cmd\\git.exe" };
    },
    async initCatalog(dir, git) {
      await pause();
      const d = dir.trim();
      if (!/^([A-Za-z]:[\\/]|\\\\|\/)/.test(d)) throw new BackendFault("invalid", "the catalog folder must be an absolute path");
      if (/game-assets/i.test(d)) throw new BackendFault("denied", "the catalog is inside the pack folder; a catalog never lives in an asset folder");
      loadEmpty();
      catalogPath = d;
      generation++;
      const created = ["packs/", ".gitignore", ".gitattributes", ...(git ? [".git/"] : [])];
      return { created, git, warnings: [], state: appState() };
    },

    // ---- pack update, listings, CLI (WP-69)
    async pickFile() {
      throw new BackendFault("unsupported", "The file picker is only available in the desktop app. Type the file path instead.");
    },
    async preflightUpdate(pack, dir) {
      await pause();
      need();
      const p = packOf(pack);
      if (!isAbs(dir)) throw new BackendFault("invalid", "the release folder must be an absolute path");
      return mockUpdatePreflight(p, dir, { catalog: catalogPath, roots });
    },
    async stageUpdate(req: StageUpdateRequest) {
      await pause();
      need();
      catalogJobIdle();
      const p = packOf(req.pack);
      if (!isAbs(req.dir)) throw new BackendFault("invalid", "the release folder must be an absolute path");
      if (req.seq != null) {
        if (req.seq <= 1) throw new BackendFault("invalid", `sequence ${req.seq} is not above the committed sequence 1 of pack ${p.pack}`);
      } else if (compareVersions(req.version, p.release) <= 0) {
        throw new BackendFault("invalid", `version ${req.version} does not sort after the current release ${p.release}; give a sequence number above 1 to stage it anyway`);
      }
      const pf = mockUpdatePreflight(p, req.dir, { catalog: catalogPath, roots });
      const blocking = pf.notes.find((n) => n.blocking);
      if (blocking) throw new BackendFault("denied", blocking.message);
      const files = Math.min(pf.files, 6000);
      return runSteps(
        "update",
        p.pack,
        [
          { stage: "walk", ticks: 2, total: 0 },
          { stage: "hash", ticks: 10, total: files },
        ],
        () => undefined,
        () => {
          const r = mockStaged(p, p.release, req.version.trim(), pf.folder, req.seq ?? 2, roots.get(p.pack) ?? null);
          staged.set(p.pack, r);
          const g = r.blockingSubpacks.length;
          return `staged ${p.pack} ${r.to}: ${r.assets.new} new, ${r.assets.changed} changed, ${r.assets.moved} moved, ${r.assets.tombstoned} tombstoned${g ? ` (${g} sub-pack${g === 1 ? " needs" : "s need"} accepting)` : ""}; review the report, then apply or discard`;
        },
      );
    },
    async getStagedUpdate(pack) {
      await pause();
      need();
      const r = staged.get(pack);
      return r ? { ...r, currentRoot: roots.get(pack) ?? null } : null;
    },
    async applyUpdate(req: ApplyUpdateRequest) {
      await pause();
      need();
      catalogJobIdle();
      const r = staged.get(req.pack);
      if (!r || r.to !== req.version) throw new BackendFault("not_found", `no staged update ${req.version} of pack ${req.pack}; stage it first`);
      const n = r.assets.new + r.assets.changed;
      return runSteps(
        "update",
        req.pack,
        [
          { stage: "apply", ticks: 2, total: 0 },
          ...(req.chain ? [{ stage: "analyze", ticks: 4, total: n }, { stage: "thumbs", ticks: 4, total: n }, { stage: "classify", ticks: 2, total: 0 }] : []),
        ],
        (stage) => {
          if (stage !== "apply") return;
          const missingAccept = r.blockingSubpacks.filter((s) => !req.acceptTombstones.includes(s));
          if (missingAccept.length) return `refused: the tombstone gate fires for ${missingAccept.join(", ")}; accept it with --accept-tombstones (more than 20% of the sub-pack's active assets would be tombstoned)`;
          releases.set(req.pack, r.to);
          if (req.relink && r.sourceKind === "folder") {
            roots.set(req.pack, r.sourcePath);
            missing.delete(req.pack);
          }
          staged.delete(req.pack);
          backend.__bump();
        },
        () => `applied ${req.pack} ${r.to} (seq ${r.seq})${req.relink ? `; folder set to ${r.sourcePath}` : ""}${req.chain ? `; ${n} analyzed; ${n} thumbnails; ${Math.round(n * 0.8)} classified` : ""}`,
      );
    },
    async discardUpdate(pack, version) {
      await pause();
      need();
      if (jobs.find((j) => j.job === "update")?.state === "running") throw new BackendFault("unavailable", "a pack update is running; cancel it first");
      const r = staged.get(pack);
      if (!r || r.to !== version) return false;
      staged.delete(pack);
      return true;
    },
    async preflightListing(req) {
      await pause();
      need();
      if (!isAbs(req.file)) throw new BackendFault("invalid", "the listing must be an absolute path");
      if (req.refsFrom && req.refsFrom.trim() && !isAbs(req.refsFrom)) throw new BackendFault("invalid", "the references folder must be an absolute path");
      return { ...mockListingPreflight(req, packList().map((p) => p.pack)), license: mockListingLicense(req.file, req.refsFrom?.trim() || null) };
    },
    async addPackListing(req: AddListingRequest) {
      await pause();
      need();
      catalogJobIdle();
      if (packList().some((p) => p.pack === req.pack)) throw new BackendFault("denied", `pack ${req.pack} is already in this catalog; choose another pack ID (or use Update pack for a new release)`);
      const pf = mockListingPreflight({ file: req.listing, format: req.format, refsFrom: req.refsFrom, ignore: req.ignore }, []);
      if (pf.error) throw new BackendFault("invalid", `line ${pf.error.line}: ${pf.error.message}`);
      const assets = 5512;
      return runSteps(
        "pack",
        req.pack,
        [...(req.refsFrom ? [{ stage: "refs", ticks: 8, total: pf.refBearing }] : []), { stage: "listing", ticks: 2, total: 0 }],
        (stage) => {
          if (stage !== "listing") return;
          if (!req.refsFrom && !req.allowMissingRefs) return `${pf.refBearing} reference-bearing file(s) have no references (a listing has no bytes), so the grouping would differ from the one the files give; pass --refs-from DIR with a folder that holds the same bytes, or --allow-missing-refs to continue anyway`;
          const wasEmpty = (cat?.assets.length ?? 0) === 0 && added.length === 0;
          if (wasEmpty) load();
          added.push({ pack: req.pack, title: req.title || req.pack, license: req.license || undefined, commitToRepo: false, release: req.version, assets, available: false });
          backend.__bump();
        },
        () => `added ${req.pack} ${req.version} from a listing: ${pf.kept} files, ${assets} assets; no folder is recorded (use Update pack with a newer release folder)`,
      );
    },
    async cliInfo(): Promise<CliInfo> {
      await pause();
      const dir = "C:\\Users\\me\\AppData\\Local\\Assetarium";
      const searched = [`${dir}\\assetarium-cli.exe`];
      if (options.cliMissing) return { found: false, path: null, searched: ["C:\\Projects\\assetarium\\target\\debug\\assetarium-cli.exe", "C:\\Projects\\assetarium\\target\\release\\assetarium-cli.exe"], buildCommand: "cargo build -p assetarium-cli", mcpCommand: null, mcpImportCommands: [] };
      const path = searched[0];
      const projects = ["C:\\Projects\\sample-godot-game", "C:\\Projects\\prototype-two"];
      return {
        found: true,
        path,
        searched,
        buildCommand: "cargo build -p assetarium-cli",
        mcpCommand: `claude mcp add assetarium -- "${path}" mcp`,
        mcpImportCommands: projects.map((p) => ({ project: p, command: `claude mcp add assetarium -- "${path}" mcp --allow-import "${p}"` })),
      };
    },

    // Licence (contract v5 §19.24.3, WP-71U) and hidden formats (§19.25.6).
    async getPackLicense(pack): Promise<PackLicenseReport> {
      await pause();
      need();
      const p = packList().find((x) => x.pack === pack);
      if (!p) throw new BackendFault("not_found", `no pack ${pack} in the catalog`);
      const current = licenseInfoOf(p);
      const root = roots.get(pack);
      return { pack, ...(current ? { current } : {}), ...(p.available && root ? { detection: mockPackDetect(root, p.license) } : {}) };
    },
    async setPackLicense(req: SetLicenseRequest): Promise<SetLicenseResult> {
      await pause();
      need();
      const p = packList().find((x) => x.pack === req.pack);
      if (!p) throw new BackendFault("not_found", `no pack ${req.pack} in the catalog`);
      if (jobs.some((j) => (j.job === "pack" || j.job === "update") && j.state === "running")) throw new BackendFault("unavailable", "the catalog is locked by a running pack job; try again when it finishes");
      const l = req.license;
      if (l && !/^[A-Za-z0-9][A-Za-z0-9.+-]{0,63}$/.test(l.id) && !/^LicenseRef-[A-Za-z0-9.-]{1,64}$/.test(l.id)) throw new BackendFault("invalid", `licence id ${JSON.stringify(l.id)} is not an SPDX-style identifier`);
      if (l?.file && (/^[\\/]|\\|(^|\/)\.\.(\/|$)|^[A-Za-z]:/.test(l.file) || /missing/i.test(l.file))) throw new BackendFault("invalid", `${l.file} is not a file of the current release of ${req.pack}`);
      const before = licenseInfoOf(p);
      const after: LicenseInfo | undefined = l ? { id: l.id, ...(l.file ? { file: l.file } : {}), commitToRepo: l.commitToRepo ?? before?.commitToRepo ?? "forbidden" } : undefined;
      const changed = JSON.stringify(before ?? null) !== JSON.stringify(after ?? null);
      const st = staged.get(req.pack);
      const stagedUpdates = changed && st ? [st.to] : [];
      if (changed) {
        licenses.set(req.pack, after ?? null);
        backend.__bump();
      }
      return {
        pack: req.pack,
        ...(before ? { before } : {}),
        ...(after ? { after } : {}),
        changed,
        stagedUpdates,
        // The texts of asset_catalog::ingest::set_license.
        warnings: [
          ...(changed ? [`the catalog has an uncommitted change (packs/${req.pack}/pack.yaml); commit it with git`] : []),
          ...(stagedUpdates.length ? [`staged update(s) ${stagedUpdates.join(", ")} of pack ${req.pack} were staged with the old pack.yaml; stage again before applying`] : []),
        ],
      };
    },
    async setHiddenFormats(formats) {
      await pause();
      hiddenFormats = [...new Set(formats.map((f) => f.trim().toLowerCase()).filter((f) => /^[a-z0-9][a-z0-9_-]{0,15}$/.test(f)))].slice(0, 64);
      return [...hiddenFormats];
    },

    async onEvent(cb): Promise<Unlisten> {
      listeners.add(cb);
      return () => void listeners.delete(cb);
    },
  };

  if (typeof window !== "undefined") (window as unknown as { __assetariumMock: unknown }).__assetariumMock = { bump: () => backend.__bump() };
  return backend;
}

function encodeRowsBuffer(generation: number, rows: Uint32Array): ArrayBuffer {
  const buf = new ArrayBuffer(16 + rows.length * 4);
  const dv = new DataView(buf);
  "ASR1".split("").forEach((c, i) => dv.setUint8(i, c.charCodeAt(0)));
  dv.setUint32(4, rows.length, true);
  dv.setBigInt64(8, BigInt(generation), true);
  new Uint32Array(buf, 16, rows.length).set(rows); // platform is little-endian
  return buf;
}

