// Mock catalog management (WP-68): a preflight that imitates the backend's findings from the typed
// path alone (no file system in the browser), and the suggestion rules of
// crates/assetarium-app/src/commands/catalog_admin.rs.
import type { PackPreflight, PreflightNote } from "../types";
import { mockDetect } from "./license";

const RULE_PACKS = ["default", "kaykit", "kenney", "limezu"];

function publisherOf(name: string): [string, string] | null {
  const n = name.toLowerCase().replace(/[ _-]/g, "");
  if (n.includes("kaykit")) return ["kaykit", "KayKit"];
  if (n.includes("kenney")) return ["kenney", "Kenney"];
  if (n.includes("limezu") || n.includes("modernexteriors") || n.includes("moderninteriors")) return ["limezu", "LimeZu"];
  return null;
}

const tokens = (name: string) => name.split(/[\s\-_()[\]]+/).filter(Boolean);

function versionToken(t: string): [string, boolean] | null {
  const pre = /^[vV]/.test(t);
  const v = pre ? t.slice(1) : t;
  if (!/^\d+(\.\d+)*$/.test(v)) return null;
  return [v, pre || v.includes(".")];
}

export function versionIn(name: string): string | null {
  let out: string | null = null;
  for (const t of tokens(name)) {
    const v = versionToken(t);
    if (v && v[1]) out = v[0];
  }
  return out;
}

export function slugify(name: string): string {
  const words: string[] = [];
  for (const t of tokens(name)) {
    const v = versionToken(t);
    if (v && v[1]) continue;
    for (const part of t.toLowerCase().replace(/[^a-z0-9]/g, "-").split("-")) {
      if (!part || ["the", "win", "of", "and"].includes(part)) continue;
      words.push(part);
    }
  }
  return words.join("-").slice(0, 48).replace(/-+$/, "");
}

export function suggestFor(path: string, taken: readonly string[]): { pack: string; title: string; version: string | null; rules: string } {
  const names = path.replace(/[\\/]+$/, "").split(/[\\/]/).filter(Boolean).reverse().slice(0, 4);
  const name = names[0] ?? "";
  const publisher = names.map(publisherOf).find(Boolean) ?? null;
  const version = names.map(versionIn).find(Boolean) ?? null;
  let slug = slugify(name);
  let title = name.trim();
  if (publisher && !slug.replace(/-/g, "").includes(publisher[0])) {
    slug = `${publisher[0]}-${slug}`;
    if (!title.toLowerCase().includes(publisher[0])) title = `${publisher[1]} ${title}`;
  }
  slug = slug.slice(0, 48).replace(/-+$/, "");
  if (!/^[a-z0-9][a-z0-9-]{1,47}$/.test(slug)) slug = "pack";
  let pack = slug;
  for (let n = 2; taken.includes(pack); n++) pack = `${slug.slice(0, 48 - String(n).length - 1).replace(/-+$/, "")}-${n}`;
  return { pack, title, version, rules: publisher?.[0] ?? "default" };
}

const note = (code: PreflightNote["code"], blocking: boolean, message: string, extra: Partial<PreflightNote> = {}): PreflightNote => ({ code, blocking, message, ignore: null, folders: [], ...extra });

/** What the mock "finds" in `path`: deterministic from the text. */
export function mockPreflight(path: string, opts: { catalog: string; roots: Map<string, string>; taken: string[] }): PackPreflight {
  const folder = path.trim().replace(/[\\/]+$/, "");
  const lower = folder.toLowerCase();
  const name = folder.split(/[\\/]/).pop() ?? folder;
  const notes: PreflightNote[] = [];
  const cat = opts.catalog.toLowerCase();
  if (lower === cat || lower.startsWith(cat + "\\") || lower.startsWith(cat + "/")) notes.push(note("inside_catalog", true, "This folder is inside the catalog. Pack folders live outside the catalog."));
  else if (cat.startsWith(lower + "\\") || cat.startsWith(lower + "/")) notes.push(note("contains_catalog", true, "The catalog is inside this folder. A catalog never lives in an asset folder."));
  for (const [pack, root] of opts.roots) {
    const r = root.toLowerCase();
    if (r === lower) notes.push(note("already_registered", true, `This folder is already the folder of pack ${pack}. For a new release of it use Update pack.`));
    else if (lower.startsWith(r + "\\") || lower.startsWith(r + "/")) notes.push(note("inside_pack_root", true, `This folder is inside the folder of pack ${pack}; its files are already in the catalog.`));
  }
  let top = ["Models", "Textures", "Previews"];
  if (/kenney/i.test(name) && /all-in-1/i.test(name)) {
    top = ["2D assets", "3D assets", "Archive", "Audio", "UI assets"];
    const folders = ["2D assets", "3D assets", "Audio", "UI assets"];
    notes.push(note("kenney_bundle_root", false, `This looks like the Kenney all-in-one bundle. The kenney rule pack matches sub-pack names, so add each top folder (${folders.join(", ")}) as its own pack instead.`, { folders }));
  }
  const nested: string[] = [];
  if (/kaykit/i.test(name)) {
    nested.push("okf-kaykit-assets");
    top = ["Adventurers", "Dungeon Remastered", "okf-kaykit-assets", "Platformer"];
    notes.push(note("nested_repo", false, "okf-kaykit-assets/ holds its own git repository. The scanner skips it either way (the add lists it as a warning); ignoring it records that in pack.yaml.", { ignore: "okf-kaykit-assets/**", folders: ["okf-kaykit-assets"] }));
  }
  let h = 0;
  for (const c of folder) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const big = /kenney|kaykit/i.test(name);
  const files = big ? 30_000 + (h % 9000) : 120 + (h % 2400);
  const complete = !big;
  if (!complete) notes.push(note("walk_truncated", false, `Counted for 1.5 s and stopped: the folder holds at least ${files.toLocaleString("en-US")} files. Adding it takes a while; it runs in the background.`));
  const sug = suggestFor(folder, opts.taken);
  return {
    folder,
    name,
    suggestedPack: sug.pack,
    suggestedTitle: sug.title,
    suggestedVersion: sug.version,
    suggestedRules: sug.rules,
    rulePacks: RULE_PACKS,
    files,
    bytes: files * 48_213,
    complete,
    elapsedMs: complete ? 40 + (h % 300) : 1500,
    topFolders: top,
    nestedRepos: nested,
    notes,
    blocked: notes.some((n) => n.blocking),
    license: mockDetect(folder) ?? { candidates: [], ambiguous: false, complete: true },
  };
}
