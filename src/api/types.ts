// Assetarium UI <-> backend types. Contract v5 §19.5.3: mirrors crates/assetarium-app/src/dto.rs
// and the asset-catalog DTOs it re-exports, field for field (camelCase). Frozen by WP-40; a
// change is a contract change. Owner after the freeze: WP-61 together with the lead.

export type AssetId = string; // "ast_" + 8 Crockford chars

export interface AppError {
  kind:
    | "no_catalog"
    | "not_found"
    | "invalid"
    | "stale"
    | "denied"
    | "unavailable"
    | "unsupported"
    | "io"
    | "error";
  message: string;
}

export interface Settings {
  cellSize: number;
  autoAnalyze: boolean;
  background: "checker" | "white" | "dark";
  preferredFormat: "gltf" | "glb" | "fbx" | "obj";
  viewerGrid: boolean;
}

export interface PackDto {
  pack: string;
  title: string;
  publisher?: string;
  license?: string;
  commitToRepo: boolean;
  release: string;
  assets: number;
  available: boolean;
}

export interface CatalogInfo {
  path: string;
  generation: number;
  packs: PackDto[];
  assets: number;
  warnings: string[];
}

export interface JobStatus {
  /** `pack` (WP-68): adding a pack, then analyze, thumbnails and classify it; listed once run.
   *  `update` (WP-69): staging a new release of a pack, or applying it (terminal message starts
   *  with `staged ` or `applied ` / `nothing to apply`). */
  job: "analyze" | "thumbs" | "pack" | "update";
  state: "idle" | "running" | "done" | "failed" | "canceled";
  done: number;
  total: number;
  pack: string | null;
  message: string | null;
}

export interface AppState {
  version: string;
  platform: "windows" | "linux" | "macos" | "bridge" | "mock";
  catalog: CatalogInfo | null;
  setupNeeded: boolean;
  setupProblem: string | null;
  settings: Settings;
  jobs: JobStatus[];
}

export interface FilterSpec {
  packs?: string[];
  subpacks?: string[];
  kinds?: string[];
  categories?: string[];
  tags?: string[];
  formats?: string[];
  licenses?: string[];
  rigged?: boolean | null;
  animated?: boolean | null;
  tileSize?: number | null;
  folder?: string | null;
  facets?: [string, string][];
  status?: "active" | "tombstoned" | "any" | null;
}

export interface SearchQuery {
  query: string;
  filters: FilterSpec;
}

/** Decoded `search` reply (binary "ASR1": u32 count, i64 generation, u32 rows, little-endian). */
export interface SearchRows {
  generation: number;
  rows: Uint32Array;
}

export interface FacetValue {
  value: string;
  count: number;
}

export interface FacetGroup {
  name: string;
  values: FacetValue[];
  other: number;
}

export interface FacetCounts {
  generation: number;
  total: number;
  groups: FacetGroup[];
}

export interface AssetCard {
  row: number;
  id: AssetId;
  handle: string;
  name: string;
  kind: string;
  media: string;
  pack: string;
  subpack: string | null;
  category: string | null;
  tags: string[];
  formats: string[];
  status: "active" | "tombstoned";
  rigged: boolean;
  animated: boolean;
  thumbVersion: string;
  matchField: string | null;
}

export interface CardsResponse {
  generation: number;
  cards: AssetCard[];
}

export interface RepDto {
  format: string;
  path: string;
  size?: number;
  hash: string;
}

export interface CompanionDto {
  path: string;
  via: string;
}

export interface TagDto {
  tag: string;
  source: "fact" | "publisher" | "rules" | "llm" | "override" | "folder";
  confidence?: number;
  provisional: boolean;
}

export interface KitMembership {
  kit: string;
  role: string;
}

export interface RepAnalysis {
  format: string;
  path: string;
  analyzer: string;
  status: "ok" | "partial" | "failed" | "missing";
  reason?: string;
  facts: unknown;
}

export interface AssetAnalysis {
  reps: RepAnalysis[];
  truncated: boolean;
}

export interface AssetDetail {
  id: AssetId;
  handle: string;
  redirectedFrom?: string;
  name: string;
  kind: string;
  media: string;
  category?: string;
  pack: string;
  subpack?: string;
  license?: string;
  status: string;
  firstSeen: string;
  lastSeen: string;
  changedIn?: string;
  reps: RepDto[];
  companions: Record<string, CompanionDto[]>;
  companionsTruncated?: boolean;
  tags: TagDto[];
  facets: Record<string, string[]>;
  kits: KitMembership[];
  analysis?: AssetAnalysis;
}

export interface PackFile {
  rel: string;
  packPath: string;
  size: number;
}

export interface SheetGrid {
  tileW: number;
  tileH: number;
  cols: number;
  rows: number;
  margin: number;
  spacing: number;
  confidence: number;
  method: string;
  frames: [string, number, number, number, number][];
}

export interface ViewerSource {
  kind: "model" | "image" | "sheet" | "audio" | "font" | "none";
  format: string | null;
  main: PackFile | null;
  files: PackFile[];
  rig: string | null;
  clips: string[];
  width: number | null;
  height: number | null;
  grid: SheetGrid | null;
  durationMs: number | null;
  problem: string | null;
}

export interface AssetView {
  detail: AssetDetail;
  analysis: AssetAnalysis | null;
  viewer: ViewerSource;
  formats: string[];
  available: boolean;
}

export interface RelatedAsset {
  id: AssetId;
  handle: string;
  name: string;
  kind: string;
  pack: string;
  formats: string[];
  [extra: string]: unknown;
}

export interface RelatedResponse {
  id: AssetId;
  mode: "family" | "kit" | "subpack" | "rig";
  related: RelatedAsset[];
  [extra: string]: unknown;
}

export interface ClipSource {
  assetId: AssetId;
  name: string;
  format: string;
  main: PackFile;
  files: PackFile[];
  clips: string[];
}

export interface ProjectDto {
  path: string;
  exists: boolean;
  engine: string | null;
}

export interface ImportItem {
  id: AssetId;
  format?: string | null;
  dest?: string | null;
}

/** asset-catalog SyncResult (subset the UI shows; other keys pass through). */
export interface SyncResult {
  written: { dest: string; hash: string }[];
  removed: string[];
  kept: { dest: string; reason: string }[];
  skipped: { id: string; reason: string }[];
  lockUpdated: boolean;
  [extra: string]: unknown;
}

export interface TagRequest {
  ids: AssetId[];
  add?: string[];
  remove?: string[];
  category?: string | null;
  kind?: string | null;
  facets?: string[];
  note?: string | null;
  reviewed?: boolean;
}

export interface TagResult {
  updated: { id: AssetId; tags: string[]; category: string | null }[];
  files: string[];
  notFound: string[];
}

/** asset-catalog TaxonomyResponse / KitsResponse / FolderListingDto: passed through as JSON. */
export type TaxonomyResponse = Record<string, unknown>;
export type KitsResponse = Record<string, unknown>;
export type FolderListing = Record<string, unknown>;

export type AppEvent =
  | { type: "catalog-changed"; generation: number }
  | ({ type: "job-progress" } & JobStatus);

// ---------------------------------------------------------------- catalog management (WP-68)
// Mirrors the WP-68 additions to crates/assetarium-app/src/dto.rs.

export interface PreflightNote {
  code:
    | "inside_catalog"
    | "contains_catalog"
    | "already_registered"
    | "inside_pack_root"
    | "contains_pack_root"
    | "kenney_bundle_root"
    | "nested_repo"
    | "walk_truncated"
    | "empty"
    | "refused";
  blocking: boolean;
  message: string;
  /** Pack-relative ignore glob the UI offers to add (`nested_repo`). */
  ignore: string | null;
  folders: string[];
}

export interface PackPreflight {
  folder: string;
  name: string;
  suggestedPack: string;
  suggestedTitle: string;
  suggestedVersion: string | null;
  suggestedRules: string;
  rulePacks: string[];
  files: number;
  bytes: number;
  /** The bounded walk finished (otherwise `files` is a lower bound). */
  complete: boolean;
  elapsedMs: number;
  topFolders: string[];
  nestedRepos: string[];
  notes: PreflightNote[];
  blocked: boolean;
}

export interface AddPackRequest {
  dir: string;
  pack: string;
  version: string;
  title?: string | null;
  license?: string | null;
  rules?: string | null;
  sha256?: boolean;
  ignore?: string[];
  /** Then analyze, render thumbnails and classify the new pack. */
  chain?: boolean;
}

export interface PackInfo {
  pack: string;
  title: string;
  release: string;
  assets: number;
  license: string | null;
  root: string | null;
  rootStatus: "available" | "missing" | "unset";
  /** Version of a staged update waiting for review (WP-69). */
  staged?: string | null;
}

/** asset-catalog `PackLocateResult`. */
export interface PackLocateResult {
  pack: string;
  root: string;
  verified: number;
}

export interface GitInfo {
  found: boolean;
  path: string | null;
}

export interface InitCatalogResult {
  created: string[];
  git: boolean;
  warnings: string[];
  state: AppState;
}

// ---------------------------------------------------------------- pack update, listings, CLI (WP-69)
// Mirrors the WP-69 additions to crates/assetarium-app/src/dto.rs.

/** `preflight_update`: the new release folder of a pack, checked. Notes reuse `PreflightNote`
 *  codes, plus `same_root` (the folder the pack already uses; a warning). */
export interface UpdatePreflight {
  pack: string;
  title: string;
  currentRelease: string;
  currentSeq: number;
  currentRoot: string | null;
  folder: string;
  name: string;
  suggestedVersion: string | null;
  suggestedAfterCurrent: boolean;
  files: number;
  bytes: number;
  complete: boolean;
  elapsedMs: number;
  topFolders: string[];
  nestedRepos: string[];
  notes: (Omit<PreflightNote, "code"> & { code: PreflightNote["code"] | "same_root" })[];
  blocked: boolean;
}

export interface StageUpdateRequest {
  pack: string;
  dir: string;
  version: string;
  /** Explicit sequence number (for a version that sorts before the current release). */
  seq?: number | null;
  /** Forget the saved walk of the folder. */
  rescan?: boolean;
}

export interface UpdateFiles {
  unchanged: number;
  movedSameKey: number;
  movedBlobOnly: number;
  changed: number;
  new: number;
  removed: number;
  ignored: number;
  unindexable: number;
  unreadable: number;
  keyCollision: number;
  refsMissing: number;
}

export interface UpdateAssets {
  unchanged: number;
  moved: number;
  changed: number;
  new: number;
  tombstoned: number;
  revived: number;
}

export interface UpdateSubpack {
  folder: string | null;
  slug: string;
  /** `blob:0.975` | `keys:0.950` | `new` | `root` | `gone` */
  signal: string;
  tombstoned: number;
  activeBefore: number;
  /** The tombstone gate fires (blocking until accepted). */
  gate: boolean;
}

export interface UpdateAttention {
  blocking: boolean;
  code: "tombstone_gate" | "representation_lost" | "handle_changed" | "subpack_gone" | "subpack_new" | "refs_missing" | "project_unreadable" | string;
  subpack: string | null;
  asset: string | null;
  reason: string;
  detail: string | null;
}

export interface UpdateImpact {
  project: string;
  asset: string;
  status: "moved" | "changed" | "revived" | "tombstoned" | string;
  format: string;
}

/** A staged update waiting for Apply or Discard (machine-local; the catalog is unchanged). */
export interface StagedUpdate {
  pack: string;
  from: string;
  to: string;
  seq: number;
  sourceKind: "folder" | "listing" | string;
  sourcePath: string;
  stagingDir: string;
  /** The first input changed since staging: Apply would be refused; stage again. */
  stale: string | null;
  files: UpdateFiles;
  assets: UpdateAssets;
  subpacks: UpdateSubpack[];
  /** Blocking first; at most 200 (see attentionTotal). */
  attention: UpdateAttention[];
  attentionTotal: number;
  blockingSubpacks: string[];
  impact: UpdateImpact[];
  impactTotal: number;
  impactProjects: number;
  reclassify: number;
  currentRoot: string | null;
}

export interface ApplyUpdateRequest {
  pack: string;
  version: string;
  acceptTombstones: string[];
  /** Point the pack's folder at the folder the release was staged from. */
  relink: boolean;
  /** Then analyze, render thumbnails and classify (only new and changed work is done). */
  chain: boolean;
}

export type ListingFormat = "okf" | "assetarium" | "hashlist";

export interface ListingPreflightRequest {
  file: string;
  format: ListingFormat;
  refsFrom?: string | null;
  ignore?: string[];
}

export interface ListingProblem {
  line: number | null;
  message: string;
}

export interface ListingPreflight {
  file: string;
  format: ListingFormat;
  bytes: number;
  lines: number;
  listed: number;
  kept: number;
  ignored: number;
  unindexable: number;
  keyCollisions: number;
  hashes: string[];
  error: ListingProblem | null;
  refBearing: number;
  refsCached: number;
  refsNeeded: number;
  refsFrom: string | null;
  refsSamePath: number | null;
  refsCheckedAll: boolean;
  suggestedPack: string;
  suggestedTitle: string;
  suggestedVersion: string | null;
  suggestedRules: string;
  rulePacks: string[];
  /** Codes `listing_error` | `refs_needed` | `refs_unmatched` | `refs_folder` | `url_files` |
   *  `nested_repo` | `unindexable` (PreflightNote shape; `url_files` carries `ignore: "*.url"`). */
  notes: (Omit<PreflightNote, "code"> & { code: string })[];
  blocked: boolean;
}

export interface AddListingRequest {
  listing: string;
  format: ListingFormat;
  refsFrom?: string | null;
  allowMissingRefs?: boolean;
  pack: string;
  version: string;
  title?: string | null;
  license?: string | null;
  rules?: string | null;
  sha256?: boolean;
  ignore?: string[];
}

export interface CliProjectCommand {
  project: string;
  command: string;
}

export interface CliInfo {
  found: boolean;
  path: string | null;
  searched: string[];
  buildCommand: string;
  mcpCommand: string | null;
  mcpImportCommands: CliProjectCommand[];
}
