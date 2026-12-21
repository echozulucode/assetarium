// @vitest-environment node
// Every JSON fixture written by WP-61's `dto_json_fixtures` test must parse into its TS type.
// A missing fixture directory is a failed checkout.
//
// The typed key tables below are compile-time checked: adding or removing a field in
// `types.ts` without touching this file fails `tsc -b`. At run time each fixture is checked for
// exactly those keys (required ones present, nothing unknown, camelCase only).
import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import type {
  AppState,
  AssetCard,
  AssetDetail,
  AssetView,
  CardsResponse,
  CatalogInfo,
  FacetCounts,
  FacetGroup,
  JobStatus,
  LicenseCandidate,
  LicenseDetection,
  LicenseInfo,
  LicenseSpec,
  PackDto,
  PackFile,
  PackLicenseReport,
  RasterView,
  RigMatch,
  RigSummary,
  SetLicenseRequest,
  SetLicenseResult,
  Settings,
  SheetGrid,
  SyncResult,
  Timeline,
  ViewerSource,
} from "./types";

/** `true` = required key, `false` = optional key. The mapped type forces one entry per field. */
type Keys<T> = { [K in keyof T]-?: boolean };

const settings: Keys<Settings> = { cellSize: true, autoAnalyze: true, background: true, preferredFormat: true, viewerGrid: true };
const pack: Keys<PackDto> = { pack: true, title: true, publisher: false, license: false, commitToRepo: true, release: true, assets: true, available: true, own: false, licenseDetected: false };
const catalog: Keys<CatalogInfo> = { path: true, generation: true, packs: true, assets: true, warnings: true };
const job: Keys<JobStatus> = { job: true, state: true, done: true, total: true, pack: true, message: true };
const appState: Keys<AppState> = {
  version: true, platform: true, catalog: true, setupNeeded: true, setupProblem: true, settings: true, jobs: true, hiddenFormats: true,
};
const card: Keys<AssetCard> = {
  row: true, id: true, handle: true, name: true, kind: true, media: true, pack: true, subpack: true, category: true, tags: true,
  formats: true, status: true, rigged: true, animated: true, thumbVersion: true, matchField: true,
};
const cards: Keys<CardsResponse> = { generation: true, cards: true };
const facetGroup: Keys<FacetGroup> = { name: true, values: true, other: true };
const facets: Keys<FacetCounts> = { generation: true, total: true, groups: true, hiddenFormats: true, hiddenExcluded: true };
const grid: Keys<SheetGrid> = { tileW: true, tileH: true, cols: true, rows: true, margin: true, spacing: true, confidence: true, method: true, frames: true };
const viewer: Keys<ViewerSource> = {
  kind: true, format: true, main: true, files: true, rig: true, clips: true, width: true, height: true, grid: true, durationMs: true, problem: true,
  view: false,
};
const view: Keys<AssetView> = { detail: true, analysis: true, viewer: true, formats: true, available: true };
const detail: Keys<AssetDetail> = {
  id: true, handle: true, redirectedFrom: false, name: true, kind: true, media: true, category: false, pack: true, subpack: false, license: false,
  status: true, firstSeen: true, lastSeen: true, changedIn: false, reps: true, companions: true, companionsTruncated: false, tags: true,
  facets: true, kits: true, analysis: false, rig: false,
};
// Contract v5 §19.24 / §19.25 (WP-71/72-F).
const rigMatch: Keys<RigMatch> = {
  signature: true, relation: true, joints: true, assets: true, animations: true, missingHere: true, missingThere: true, missingTruncated: false,
};
const rigSummary: Keys<RigSummary> = { signature: true, joints: true, complete: true, matches: true, matchesTruncated: true };
const licenseCandidate: Keys<LicenseCandidate> = { path: true, bytes: true, kind: true, suggested: false, evidence: false, duplicates: false };
const licenseDetection: Keys<LicenseDetection> = { candidates: true, suggested: false, suggestedFile: false, ambiguous: true, complete: true };
const licenseSpec: Keys<LicenseSpec> = { id: true, file: false, commitToRepo: false };
const licenseInfo: Keys<LicenseInfo> = { id: true, file: false, commitToRepo: true, detected: false };
const setLicenseRequest: Keys<SetLicenseRequest> = { pack: true, license: false };
const setLicenseResult: Keys<SetLicenseResult> = { pack: true, before: false, after: false, changed: true, stagedUpdates: true, warnings: true };
const packLicenseReport: Keys<PackLicenseReport> = { pack: true, current: false, detection: false, own: true };
const rasterView: Keys<RasterView> = { sizes: true, version: true, width: false, height: false, timeline: false };
// Contract v5 §19.26.5 / §19.26.8 (WP-76F).
const timeline: Keys<Timeline> = { frames: true, frameRate: true, sample: true, sizes: true };
const packFile: Keys<PackFile> = { rel: true, packPath: true, size: true, alias: false };
const sync: Keys<SyncResult> = { written: true, removed: true, kept: true, skipped: true, lockUpdated: true } as Keys<SyncResult>;

/** Stem of the fixture file name (lower case, letters and digits only) -> key table. */
const TABLES: Record<string, Record<string, boolean>> = {
  settings, packdto: pack, pack, catalog, cataloginfo: catalog, job, jobstatus: job, appstate: appState, state: appState,
  assetcard: card, card, cardsresponse: cards, cards, facetgroup: facetGroup, facetcounts: facets, facets, sheetgrid: grid, grid,
  viewersource: viewer, viewer, assetview: view, view, assetdetail: detail, detail, syncresult: sync, sync,
  rigmatch: rigMatch, rigsummary: rigSummary, licensecandidate: licenseCandidate, licensedetection: licenseDetection,
  licensespec: licenseSpec, licenseinfo: licenseInfo, setlicenserequest: setLicenseRequest, setlicenseresult: setLicenseResult,
  packlicensereport: packLicenseReport, rasterview: rasterView, timeline, packfile: packFile,
};

const DIR = new URL("./fixtures/", import.meta.url);
const files = readdirSync(DIR).filter((f) => f.endsWith(".json")).sort();

const snake = /^[a-z0-9]+_[a-z0-9_]+$/;
function noSnakeCase(v: unknown, path: string): void {
  if (Array.isArray(v)) v.forEach((x, i) => noSnakeCase(x, `${path}[${i}]`));
  else if (v && typeof v === "object")
    for (const [k, x] of Object.entries(v)) {
      // Facet and companion maps are keyed by data (formats, taxonomy names), not DTO fields.
      if (!/(facets|companions)$/.test(path)) expect(snake.test(k), `${path}.${k} is not camelCase`).toBe(false);
      noSnakeCase(x, `${path}.${k}`);
    }
}

function checkKeys(name: string, value: unknown, table: Record<string, boolean>): void {
  const objs = Array.isArray(value) ? value : [value];
  expect(objs.length, `${name} is empty`).toBeGreaterThan(0);
  for (const o of objs) {
    expect(o && typeof o === "object", `${name}: not an object`).toBe(true);
    const keys = Object.keys(o as object);
    for (const [k, req] of Object.entries(table)) if (req) expect(keys, `${name} lacks required key ${k}`).toContain(k);
    for (const k of keys) expect(Object.keys(table), `${name} has unknown key ${k}`).toContain(k);
  }
}

describe("compile-time key tables", () => {
  it("cover the DTOs the UI reads (a type change must update this file)", () => {
    expect(Object.keys(appState)).toHaveLength(8);
    expect(Object.keys(card)).toHaveLength(16);
  });
});

describe("JSON fixtures from WP-61 (src/api/fixtures)", () => {
  it("has at least one fixture", () => {
    expect(files.length).toBeGreaterThan(0);
  });
  for (const f of files) {
    it(`${f} parses and matches its TS type`, () => {
      const value = JSON.parse(readFileSync(new URL(f, DIR), "utf8"));
      noSnakeCase(value, f);
      const stem = f.replace(/\.json$/, "").toLowerCase().replace(/[^a-z0-9]/g, "");
      const table = TABLES[stem];
      if (table) checkKeys(f, value, table);
    });
  }
});
