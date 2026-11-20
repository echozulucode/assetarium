// Mock pack update and listings (WP-69): deterministic stand-ins for the backend's
// preflight_update / staged report / preflight_listing, from the typed paths alone (no file
// system in the browser). A folder name with "reorg" in it makes the staged report fire the
// tombstone gate on one sub-pack; a listing name with "bad" has a format error on line 17.
import type { ListingPreflight, ListingPreflightRequest, PreflightNote, StagedUpdate, UpdatePreflight } from "../types";
import { compareVersions } from "../../lib/packForm";
import { mockDetect } from "./license";
import { suggestFor, versionIn } from "./packs";

export { compareVersions };

const note = (code: string, blocking: boolean, message: string, extra: Partial<PreflightNote> = {}) => ({ code, blocking, message, ignore: null, folders: [], ...extra }) as UpdatePreflight["notes"][number];

function hashOf(s: string): number {
  let h = 0;
  for (const c of s) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return h;
}

export function mockUpdatePreflight(pack: { pack: string; title: string; release: string; assets: number; license?: string }, dir: string, ctx: { catalog: string; roots: Map<string, string> }): UpdatePreflight {
  const folder = dir.trim().replace(/[\\/]+$/, "");
  const lower = folder.toLowerCase();
  const name = folder.split(/[\\/]/).pop() ?? folder;
  const notes: UpdatePreflight["notes"] = [];
  const cat = ctx.catalog.toLowerCase();
  if (lower === cat || lower.startsWith(cat + "\\") || lower.startsWith(cat + "/")) notes.push(note("inside_catalog", true, "This folder is inside the catalog. Pack folders live outside the catalog."));
  for (const [p, root] of ctx.roots) {
    const r = root.toLowerCase();
    if (r === lower && p === pack.pack) notes.push(note("same_root", false, `This is the folder pack ${p} already uses. Staging compares the files in it now with the committed release; that is right when the new release replaced the files in place.`));
    else if (r === lower) notes.push(note("already_registered", true, `This folder is already the folder of pack ${p}. For a new release of it use Update pack.`));
    else if (lower.startsWith(r + "\\") || lower.startsWith(r + "/")) notes.push(note("inside_pack_root", true, `This folder is inside the folder of pack ${p}; its files are already in the catalog.`));
  }
  const license = mockDetect(folder) ?? { candidates: [], ambiguous: false, complete: true };
  if (license.suggested && license.suggested !== pack.license)
    notes.push(note("license_changed", false, pack.license ? `The license file ${license.suggestedFile} looks like ${license.suggested}; the pack records ${pack.license}.` : `The license file ${license.suggestedFile} looks like ${license.suggested}; the pack records no license.`));
  const h = hashOf(folder);
  const files = Math.max(40, Math.round(pack.assets * 2.6) + (h % 40));
  const names = folder.split(/[\\/]/).filter(Boolean).reverse().slice(0, 4);
  const version = names.map(versionIn).find(Boolean) ?? null;
  return {
    pack: pack.pack,
    title: pack.title,
    currentRelease: pack.release,
    currentSeq: 1,
    currentRoot: ctx.roots.get(pack.pack) ?? null,
    folder,
    name,
    suggestedVersion: version,
    suggestedAfterCurrent: version !== null && compareVersions(version, pack.release) > 0,
    files,
    bytes: files * 61_337,
    complete: true,
    elapsedMs: 60 + (h % 400),
    topFolders: ["Models", "Textures", "Samples"],
    nestedRepos: [],
    notes,
    blocked: notes.some((n) => n.blocking),
    license,
  };
}

/** The report the mock "stages" for `pack` from `from` to `version` out of `folder`. */
export function mockStaged(pack: { pack: string; assets: number }, from: string, version: string, folder: string, seq: number, currentRoot: string | null): StagedUpdate {
  const n = Math.max(20, pack.assets);
  const gate = /reorg/i.test(folder);
  const tomb = gate ? Math.round(n * 0.12) : Math.min(14, Math.round(n * 0.01));
  const changed = Math.max(1, Math.round(n * 0.004));
  const created = Math.round(n * 0.03) + 4;
  const moved = Math.round(n * 0.11);
  const unchanged = n - moved - changed - tomb;
  const subs = gate
    ? [
        { folder: "Characters", slug: `${pack.pack}-characters`, signal: "blob:1.000", tombstoned: 0, activeBefore: Math.round(n * 0.4), gate: false },
        { folder: "Props (old)", slug: `${pack.pack}-props`, signal: "blob:0.912", tombstoned: tomb, activeBefore: Math.round(n * 0.3), gate: true },
        { folder: "Props", slug: `${pack.pack}-props-2`, signal: "new", tombstoned: 0, activeBefore: 0, gate: false },
        { folder: null, slug: "_root", signal: "root", tombstoned: 0, activeBefore: 3, gate: false },
      ]
    : [
        { folder: "Characters", slug: `${pack.pack}-characters`, signal: "blob:1.000", tombstoned: 0, activeBefore: Math.round(n * 0.4), gate: false },
        { folder: "Dungeon Remastered 1.1", slug: `${pack.pack}-dungeon-remastered`, signal: "blob:0.975", tombstoned: tomb, activeBefore: Math.round(n * 0.3), gate: false },
        { folder: "Mystery Series 6", slug: `${pack.pack}-mystery-series-6`, signal: "new", tombstoned: 0, activeBefore: 0, gate: false },
        { folder: null, slug: "_root", signal: "root", tombstoned: 0, activeBefore: 3, gate: false },
      ];
  const blocking = subs.filter((s) => s.gate).map((s) => s.slug);
  const attention: StagedUpdate["attention"] = [
    ...(gate
      ? [{ blocking: true, code: "tombstone_gate", subpack: `${pack.pack}-props`, asset: null, reason: `${tomb} of ${Math.round(n * 0.3)} active assets (${((tomb / (n * 0.3)) * 100).toFixed(1)}%) would be tombstoned; more than 20% needs acceptance`, detail: null }]
      : []),
    { blocking: false, code: "subpack_new", subpack: subs[2].slug, asset: null, reason: `new sub-pack for folder ${subs[2].folder}`, detail: null },
    { blocking: false, code: "handle_changed", subpack: subs[1].slug, asset: "ast_7QK2M4XD", reason: `handle changed: ${pack.pack}/wall-corner -> ${pack.pack}/wall-corner-2`, detail: null },
  ];
  const impact: StagedUpdate["impact"] = [
    { project: "C:\\Projects\\sample-godot-game", asset: "ast_7QK2M4XD", status: "moved", format: "glb" },
    { project: "C:\\Projects\\sample-godot-game", asset: "ast_3HJ8RB2N", status: "changed", format: "png" },
    ...(gate ? [{ project: "C:\\Projects\\sample-godot-game", asset: "ast_9PW1ZD5K", status: "tombstoned", format: "gltf" }] : []),
  ];
  return {
    pack: pack.pack,
    from,
    to: version,
    seq,
    sourceKind: "folder",
    sourcePath: folder,
    stagingDir: `C:\\Users\\me\\AppData\\Local\\com.echozed.assetarium\\staging\\${pack.pack}\\${version}`,
    stale: null,
    files: { unchanged: unchanged * 4, movedSameKey: moved * 4, movedBlobOnly: 1, changed, new: created * 3, removed: tomb * 2, ignored: 10, unindexable: 0, unreadable: 0, keyCollision: 0, refsMissing: 0 },
    assets: { unchanged, moved, changed, new: created, tombstoned: tomb, revived: 0 },
    subpacks: subs,
    attention,
    attentionTotal: attention.length,
    blockingSubpacks: blocking,
    impact,
    impactTotal: impact.length,
    impactProjects: 1,
    reclassify: created + changed,
    currentRoot,
  };
}

export function mockListingPreflight(req: ListingPreflightRequest, taken: readonly string[]): ListingPreflight {
  const file = req.file.trim();
  const name = file.split(/[\\/]/).pop() ?? file;
  const refs = req.refsFrom?.trim() || null;
  const ignore = (req.ignore ?? []).map((g) => g.trim()).filter(Boolean);
  const sug = suggestFor(refs ?? file.replace(/[\\/][^\\/]*$/, ""), taken);
  const stem = name.replace(/\.[^.]+$/, "");
  const base: ListingPreflight = {
    file,
    format: req.format,
    bytes: 4_381_204,
    lines: 27_811,
    listed: 0,
    kept: 0,
    ignored: 0,
    unindexable: 0,
    keyCollisions: 0,
    hashes: [],
    error: null,
    refBearing: 0,
    refsCached: 0,
    refsNeeded: 0,
    refsFrom: refs,
    refsSamePath: null,
    refsCheckedAll: true,
    suggestedPack: sug.pack,
    suggestedTitle: sug.title,
    suggestedVersion: versionIn(stem),
    suggestedRules: sug.rules,
    rulePacks: ["default", "kaykit", "kenney", "limezu"],
    notes: [],
    blocked: false,
  };
  if (/bad/i.test(name)) {
    const error = { line: 17, message: "sha256 is not 64 lowercase hex characters" };
    return { ...base, error, notes: [note("listing_error", true, `Line 17: ${error.message}`)], blocked: true };
  }
  const urlIgnored = ignore.includes("*.url");
  const notes: ListingPreflight["notes"] = [];
  if (!urlIgnored) notes.push(note("url_files", false, "The listing names 10 .url shortcut file(s). The KayKit runbook ignores them (*.url) so the release matches the later folder.", { ignore: "*.url" }));
  const refBearing = 13_611;
  if (!refs) notes.push(note("refs_needed", true, `${refBearing.toLocaleString("en-US")} reference-bearing file(s) (.gltf, .glb, .obj, .mtl) need their references, and a listing has no bytes. Choose a folder that holds the same files (for KayKit v5: the v6.1 folder), or allow missing references (the grouping then differs).`));
  else notes.push(note("refs_unmatched", false, "371 of 13,611 file(s) checked have no file of the same size at the same path in the references folder. The add matches by content, so moved files still count; if any stay without references the add stops and says which."));
  return {
    ...base,
    listed: 27_811,
    kept: urlIgnored ? 27_801 : 27_811,
    ignored: urlIgnored ? 10 : 0,
    hashes: ["sha256"],
    refBearing,
    refsNeeded: refBearing,
    refsSamePath: refs ? 13_240 : null,
    notes,
    blocked: notes.some((n) => n.blocking),
  };
}
